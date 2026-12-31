import Darwin
import Foundation

public enum UDSFramingError: Error, LocalizedError {
    case frameTooLarge(Int)
    case unsupportedFrameKind(UInt8)
    case invalidSocketPath(String)
    case socketConnectFailed(Int32)
    case eof
    case daemonMissing
    case rpcError(code: Int, message: String)

    public var errorDescription: String? {
        switch self {
        case .frameTooLarge(let n): return "IPC frame exceeds 16 MiB (\(n) bytes)"
        case .unsupportedFrameKind(let k): return "Unsupported IPC frame kind: \(k)"
        case .invalidSocketPath(let p): return "Invalid socket path: \(p)"
        case .socketConnectFailed(let e): return "Could not connect to Soteria background service (errno \(e))"
        case .eof: return "Background service disconnected"
        case .daemonMissing: return "Could not locate bundled soteria engine binary"
        case .rpcError(_, let msg): return msg
        }
    }
}

public enum UDSCodec {
    public static let frameKindJSON: UInt8 = 0x01
    public static let maxFrameLen: Int = 16 * 1024 * 1024

    public static func encodeJSONFrame(_ payload: Data) throws -> Data {
        let totalLen = payload.count + 1
        guard totalLen >= 1 && totalLen <= maxFrameLen else {
            throw UDSFramingError.frameTooLarge(totalLen)
        }
        var out = Data(capacity: 5 + payload.count)
        var beLen = UInt32(totalLen).bigEndian
        withUnsafeBytes(of: &beLen) { out.append(contentsOf: $0) }
        out.append(frameKindJSON)
        out.append(payload)
        return out
    }

    public static func decodeFrames(from buffer: inout Data) throws -> [Data] {
        var frames: [Data] = []
        while buffer.count >= 5 {
            let totalLen = buffer.withUnsafeBytes { raw -> Int in
                let b = raw.bindMemory(to: UInt8.self)
                let len = (UInt32(b[0]) << 24)
                    | (UInt32(b[1]) << 16)
                    | (UInt32(b[2]) << 8)
                    | UInt32(b[3])
                return Int(len)
            }
            guard totalLen >= 1 && totalLen <= maxFrameLen else {
                throw UDSFramingError.frameTooLarge(totalLen)
            }
            let kind = buffer[buffer.startIndex + 4]
            guard kind == frameKindJSON else {
                throw UDSFramingError.unsupportedFrameKind(kind)
            }
            let needed = 4 + totalLen
            guard buffer.count >= needed else {
                break
            }
            let payloadStart = buffer.startIndex + 5
            let payloadEnd = buffer.startIndex + needed
            frames.append(Data(buffer[payloadStart..<payloadEnd]))
            buffer.removeFirst(needed)
        }
        return frames
    }
}

public actor UDSClient {
    private var fd: Int32 = -1
    private var nextID: Int = 1
    private var pending: [Int: CheckedContinuation<[String: Any], Error>] = [:]
    private var readSource: DispatchSourceRead?
    private var readLoopTask: Task<Void, Never>?
    private var readContinuation: AsyncStream<Data>.Continuation?
    private var readBuffer = Data()
    private var daemonProcess: Process?
    private var connectTask: Task<Void, Error>?
    private var handshakeReady = false
    private var onNotification: (@Sendable ([String: Any]) -> Void)?
    private var onHostRequest: (@Sendable (String, [String: Any]) async throws -> [String: Any])?

    public let configDir: URL
    public let socketURL: URL

    public init(configDir: URL = UDSClient.defaultConfigDir()) {
        self.configDir = configDir
        self.socketURL = configDir.appendingPathComponent("run/soteria.sock")
    }

    public static func defaultConfigDir() -> URL {
        if let env = ProcessInfo.processInfo.environment["SOTERIA_CONFIG_DIR"], !env.isEmpty {
            return URL(fileURLWithPath: env)
        }
        return FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(".soteria")
    }

    public func setNotificationHandler(_ handler: @escaping @Sendable ([String: Any]) -> Void) {
        self.onNotification = handler
    }

    public func setHostRequestHandler(
        _ handler: @escaping @Sendable (String, [String: Any]) async throws -> [String: Any]
    ) {
        self.onHostRequest = handler
    }

    public func ensureConnected() async throws {
        if fd >= 0 && handshakeReady {
            return
        }
        if let existing = connectTask {
            try await existing.value
            return
        }
        let task = Task<Void, Error> { [weak self] in
            guard let self else { throw UDSFramingError.eof }
            try await self.performConnectAndHandshake()
        }
        connectTask = task
        defer { connectTask = nil }
        try await task.value
    }

    private func performConnectAndHandshake() async throws {
        if fd >= 0 && handshakeReady {
            return
        }
        handshakeReady = false
        if fd < 0 {
            if !tryConnectExisting() {
                try startDaemon()
                var connected = false
                for _ in 0..<40 {
                    try await Task.sleep(nanoseconds: 50_000_000)
                    if tryConnectExisting() {
                        connected = true
                        break
                    }
                }
                guard connected else {
                    throw UDSFramingError.socketConnectFailed(errno)
                }
            }
        }
        let helloParams: [String: Any] = [
            "client": "Soteria.app",
            "protocol_major": 1,
            "protocol_minor": 0,
            "capabilities": ["browser.search", "browser.fetch", "wingman.execute"],
        ]
        let hello = try await call("handshake.hello", params: helloParams, skipEnsureConnected: true)

        // Automatically replace any stale running background daemon when Soteria.app was rebuilt
        // with a newer bundled `soteria` engine binary (or an older daemon lacks `wingman_flow_engine`).
        let hasWingmanEngine = (hello["wingman_flow_engine"] as? Bool) ?? false
        let runningMtime = (hello["binary_mtime"] as? NSNumber)?.uint64Value ?? 0
        let bundledMtime: UInt64 = {
            guard let bin = Self.locateDaemonBinary(),
                  let attrs = try? FileManager.default.attributesOfItem(atPath: bin.path),
                  let mod = attrs[.modificationDate] as? Date else {
                return 0
            }
            return UInt64(max(0, mod.timeIntervalSince1970))
        }()
        let isDefaultAppSocket = configDir.standardizedFileURL == Self.defaultConfigDir().standardizedFileURL
        if isDefaultAppSocket,
           (!hasWingmanEngine || (bundledMtime > 0 && runningMtime > 0 && bundledMtime > runningMtime + 1)),
           Self.locateDaemonBinary() != nil {
            let oldPID = (hello["pid"] as? NSNumber)?.int32Value ?? 0
            _ = try? await call("daemon.prepare_shutdown", params: [:], skipEnsureConnected: true)
            disconnect(error: nil)
            if oldPID > 1 {
                Darwin.kill(oldPID, SIGTERM)
            }
            try? FileManager.default.removeItem(at: socketURL)
            try? await Task.sleep(nanoseconds: 160_000_000)
            try startDaemon()
            var reconnected = false
            for _ in 0..<40 {
                try await Task.sleep(nanoseconds: 50_000_000)
                if tryConnectExisting() {
                    reconnected = true
                    break
                }
            }
            guard reconnected else {
                throw UDSFramingError.socketConnectFailed(errno)
            }
            _ = try await call("handshake.hello", params: helloParams, skipEnsureConnected: true)
        }
        handshakeReady = true
    }

    public func shutdown() async {
        if fd >= 0 {
            _ = try? await call("daemon.prepare_shutdown", params: [:])
        }
        disconnect(error: nil)
        daemonProcess?.terminate()
        daemonProcess = nil
    }

    public func restartDaemon() async throws {
        await shutdown()
        try? await Task.sleep(nanoseconds: 180_000_000)
        try await ensureConnected()
    }

    public func call(_ method: String, params: [String: Any] = [:]) async throws -> [String: Any] {
        try await call(method, params: params, skipEnsureConnected: false)
    }

    private func call(
        _ method: String,
        params: [String: Any],
        skipEnsureConnected: Bool
    ) async throws -> [String: Any] {
        if !skipEnsureConnected && (fd < 0 || !handshakeReady) {
            try await ensureConnected()
        }
        guard fd >= 0 else {
            throw UDSFramingError.eof
        }
        let reqID = nextID
        nextID += 1
        let req: [String: Any] = [
            "jsonrpc": "2.0",
            "id": reqID,
            "method": method,
            "params": params,
        ]
        let payload = try JSONSerialization.data(withJSONObject: req)
        let frame = try UDSCodec.encodeJSONFrame(payload)

        return try await withCheckedThrowingContinuation { cont in
            pending[reqID] = cont
            let writeFD = fd
            let ok = frame.withUnsafeBytes { raw -> Bool in
                guard let base = raw.baseAddress else { return false }
                var written = 0
                while written < frame.count {
                    let n = Darwin.write(writeFD, base.advanced(by: written), frame.count - written)
                    if n > 0 {
                        written += n
                    } else if errno == EINTR || errno == EAGAIN {
                        usleep(1000)
                    } else {
                        return false
                    }
                }
                return true
            }
            if !ok {
                if let lost = pending.removeValue(forKey: reqID) {
                    lost.resume(throwing: UDSFramingError.eof)
                }
                disconnect(error: UDSFramingError.eof)
            }
        }
    }

    private func startDaemon() throws {
        guard let bin = Self.locateDaemonBinary() else {
            throw UDSFramingError.daemonMissing
        }
        let proc = Process()
        proc.executableURL = bin
        if bin.lastPathComponent == "soteria-daemon" {
            proc.arguments = [
                "--config-dir", configDir.path,
                "--socket", socketURL.path,
            ]
        } else {
            proc.arguments = [
                "daemon",
                "--config-dir", configDir.path,
                "--socket", socketURL.path,
            ]
        }
        proc.standardOutput = FileHandle.nullDevice
        proc.standardError = FileHandle.nullDevice
        try proc.run()
        self.daemonProcess = proc
    }

    public static func locateCLIBinary() -> URL? {
        for key in ["SOTERIA_CLI_PATH", "SOTERIA_DAEMON_PATH"] {
            if let env = ProcessInfo.processInfo.environment[key],
               !env.isEmpty,
               FileManager.default.isExecutableFile(atPath: env) {
                return URL(fileURLWithPath: env)
            }
        }
        if let contentsDir = Bundle.main.executableURL?
            .deletingLastPathComponent()
            .deletingLastPathComponent() {
            let bundledCandidates = [
                contentsDir.appendingPathComponent("SharedSupport/bin/soteria"),
                contentsDir.appendingPathComponent("Helpers/soteria"),
                contentsDir.appendingPathComponent("Helpers/cli/soteria"),
            ]
            if let match = bundledCandidates.first(where: { FileManager.default.isExecutableFile(atPath: $0.path) }) {
                return match
            }
        }
        let cwd = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
        let candidates = [
            cwd.appendingPathComponent("target/beta/aarch64-apple-darwin/release/soteria"),
            cwd.appendingPathComponent("target/release/soteria"),
            cwd.appendingPathComponent("target/debug/soteria"),
            cwd.appendingPathComponent("../../target/beta/aarch64-apple-darwin/release/soteria"),
            cwd.appendingPathComponent("../../target/release/soteria"),
            cwd.appendingPathComponent("../../target/debug/soteria"),
        ]
        return candidates.first { FileManager.default.isExecutableFile(atPath: $0.path) }
    }

    public static func locateDaemonBinary() -> URL? {
        locateCLIBinary()
    }

    @discardableResult
    public static func installCLISymlink() throws -> URL {
        guard let target = locateCLIBinary() else {
            throw UDSFramingError.daemonMissing
        }
        let fm = FileManager.default
        let binDir = fm.homeDirectoryForCurrentUser.appendingPathComponent(".local/bin", isDirectory: true)
        try fm.createDirectory(at: binDir, withIntermediateDirectories: true)
        let linkURL = binDir.appendingPathComponent("soteria")
        if fm.fileExists(atPath: linkURL.path) || (try? fm.destinationOfSymbolicLink(atPath: linkURL.path)) != nil {
            try fm.removeItem(at: linkURL)
        }
        try fm.createSymbolicLink(at: linkURL, withDestinationURL: target)
        return linkURL
    }

    private func tryConnectExisting() -> Bool {
        let sockPath = socketURL.path
        guard sockPath.utf8.count < 104 else { return false }
        let sfd = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard sfd >= 0 else { return false }

        var noSigPipe: Int32 = 1
        Darwin.setsockopt(sfd, SOL_SOCKET, SO_NOSIGPIPE, &noSigPipe, socklen_t(MemoryLayout<Int32>.size))

        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        let bytes = Array(sockPath.utf8CString)
        guard bytes.count <= MemoryLayout.size(ofValue: addr.sun_path) else {
            Darwin.close(sfd)
            return false
        }
        withUnsafeMutablePointer(to: &addr.sun_path) { ptr in
            ptr.withMemoryRebound(to: CChar.self, capacity: bytes.count) { dst in
                for i in 0..<bytes.count {
                    dst[i] = bytes[i]
                }
            }
        }
        let addrLen = socklen_t(MemoryLayout<sa_family_t>.size + MemoryLayout<UInt8>.size + bytes.count)
        let rc = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { sa in
                Darwin.connect(sfd, sa, addrLen)
            }
        }
        if rc != 0 {
            Darwin.close(sfd)
            return false
        }

        let flags = fcntl(sfd, F_GETFL, 0)
        if flags >= 0 {
            _ = fcntl(sfd, F_SETFL, flags | O_NONBLOCK)
        }
        self.fd = sfd
        startReader(for: sfd)
        return true
    }

    private func startReader(for sfd: Int32) {
        var capturedCont: AsyncStream<Data>.Continuation?
        let stream = AsyncStream<Data> { cont in
            capturedCont = cont
        }
        guard let cont = capturedCont else { return }
        self.readContinuation = cont
        self.readLoopTask = Task { [weak self] in
            for await chunk in stream {
                await self?.ingestBytes(chunk)
            }
            await self?.disconnect(error: UDSFramingError.eof)
        }

        let queue = DispatchQueue(label: "com.soteria.uds.reader", qos: .userInitiated)
        let src = DispatchSource.makeReadSource(fileDescriptor: sfd, queue: queue)
        src.setEventHandler {
            var chunk = [UInt8](repeating: 0, count: 65_536)
            while true {
                let n = Darwin.read(sfd, &chunk, chunk.count)
                if n > 0 {
                    cont.yield(Data(chunk[0..<n]))
                } else if n == 0 {
                    cont.finish()
                    break
                } else if errno == EAGAIN || errno == EWOULDBLOCK {
                    break
                } else {
                    cont.finish()
                    break
                }
            }
        }
        src.setCancelHandler {
            cont.finish()
            Darwin.close(sfd)
        }
        self.readSource = src
        src.resume()
    }

    private func ingestBytes(_ data: Data) {
        readBuffer.append(data)
        do {
            let frames = try UDSCodec.decodeFrames(from: &readBuffer)
            for raw in frames {
                guard let obj = try JSONSerialization.jsonObject(with: raw) as? [String: Any] else {
                    continue
                }
                if let method = obj["method"] as? String {
                    if let reqID = obj["id"] {
                        let params = (obj["params"] as? [String: Any]) ?? [:]
                        let handler = self.onHostRequest
                        Task { [weak self] in
                            await self?.handleIncomingHostRequest(
                                id: reqID,
                                method: method,
                                params: params,
                                handler: handler
                            )
                        }
                    } else if method == "runtime.event",
                              let params = obj["params"] as? [String: Any] {
                        onNotification?(params)
                    }
                } else if let id = obj["id"] as? Int, let cont = pending.removeValue(forKey: id) {
                    if let err = obj["error"] as? [String: Any] {
                        let code = (err["code"] as? Int) ?? -32000
                        let msg = (err["message"] as? String) ?? "Unknown error"
                        cont.resume(throwing: UDSFramingError.rpcError(code: code, message: msg))
                    } else {
                        let res = (obj["result"] as? [String: Any]) ?? [:]
                        cont.resume(returning: res)
                    }
                }
            }
        } catch {
            disconnect(error: error)
        }
    }

    private func disconnect(error: Error?) {
        readContinuation?.finish()
        readContinuation = nil
        readLoopTask?.cancel()
        readLoopTask = nil
        readSource?.cancel()
        readSource = nil
        fd = -1
        handshakeReady = false
        readBuffer.removeAll()
        let err = error ?? UDSFramingError.eof
        let waiting = pending
        pending.removeAll()
        for (_, cont) in waiting {
            cont.resume(throwing: err)
        }
    }

    private func handleIncomingHostRequest(
        id: Any,
        method: String,
        params: [String: Any],
        handler: (@Sendable (String, [String: Any]) async throws -> [String: Any])?
    ) async {
        let response: [String: Any]
        if let handler {
            do {
                let result = try await handler(method, params)
                response = [
                    "jsonrpc": "2.0",
                    "id": id,
                    "result": result,
                ]
            } catch {
                response = [
                    "jsonrpc": "2.0",
                    "id": id,
                    "error": [
                        "code": -32000,
                        "message": error.localizedDescription,
                    ],
                ]
            }
        } else {
            response = [
                "jsonrpc": "2.0",
                "id": id,
                "error": [
                    "code": -32601,
                    "message": "Host handler not registered for \(method)",
                ],
            ]
        }
        writeFrameIfConnected(response)
    }

    private func writeFrameIfConnected(_ obj: [String: Any]) {
        guard fd >= 0,
              let payload = try? JSONSerialization.data(withJSONObject: obj),
              let frame = try? UDSCodec.encodeJSONFrame(payload) else {
            return
        }
        let writeFD = fd
        _ = frame.withUnsafeBytes { raw -> Bool in
            guard let base = raw.baseAddress else { return false }
            var written = 0
            while written < frame.count {
                let n = Darwin.write(writeFD, base.advanced(by: written), frame.count - written)
                if n > 0 {
                    written += n
                } else if errno == EINTR || errno == EAGAIN {
                    usleep(1000)
                } else {
                    return false
                }
            }
            return true
        }
    }
}
