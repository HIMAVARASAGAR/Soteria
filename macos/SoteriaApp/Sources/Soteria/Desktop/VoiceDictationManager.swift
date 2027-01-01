import AppKit
import AudioToolbox
import AVFoundation
import CoreAudio
import Foundation
import Speech

// MARK: - Public Configuration Types

public enum WingmanInputMode: String, CaseIterable, Identifiable, Sendable {
    case handsFree
    case pushToTalk
    case typeOnly

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .handsFree: return "Hands-Free"
        case .pushToTalk: return "PTT"
        case .typeOnly: return "Type"
        }
    }
}

public enum WingmanSTTEngine: String, CaseIterable, Identifiable, Sendable {
    case appleEnhanced
    case appleOnDevice
    case cloudWhisper
    case localWhisper

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .appleEnhanced: return "Apple Enhanced"
        case .appleOnDevice: return "On-Device"
        case .cloudWhisper: return "Cloud Whisper"
        case .localWhisper: return "Local Whisper"
        }
    }

    public var shortLabel: String {
        switch self {
        case .appleEnhanced: return "Enhanced"
        case .appleOnDevice: return "On-Device"
        case .cloudWhisper: return "Whisper"
        case .localWhisper: return "Local Whisper"
        }
    }

    public var isWhisper: Bool {
        self == .cloudWhisper || self == .localWhisper
    }
}

public struct AudioInputDevice: Identifiable, Equatable, Hashable, Sendable {
    public let id: String
    public let name: String
    public let isDefault: Bool

    public init(id: String, name: String, isDefault: Bool) {
        self.id = id
        self.name = name
        self.isDefault = isDefault
    }
}

// MARK: - Real-Time Audio Pipeline Box (Thread-Safe)

/// Thread-safe holder for the active recognition request, 16 kHz mono resampler,
/// adaptive noise-floor VAD with 250ms pre-roll ring buffer, TTS echo gating,
/// and Whisper PCM16 utterance accumulator.
private final class ActiveAudioCaptureBox: @unchecked Sendable {
    static let targetSampleRate: Double = 16_000.0
    static let preRollSampleCount: Int = 4_000 // 250ms @ 16 kHz
    static let hangoverSeconds: TimeInterval = 1.25
    static let maxWhisperSamples: Int = 16_000 * 30 // 30s safety cap

    private let lock = NSLock()
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var speakingTTS: Bool = false
    private var muted: Bool = false
    private var whisperMode: Bool = false
    private var pttHeld: Bool = false
    private var lastPublishedLevel: CGFloat = 0
    private var lastPublishUptime: TimeInterval = 0

    // Adaptive VAD state
    private var noiseFloorRMS: Float = 0.004
    private var vadSensitivity: Float = 0.55
    private var currentThreshold: Float = 0.014
    private var inSpeech: Bool = false
    private var lastSpeechUptime: TimeInterval = 0
    private var lastThresholdPublishUptime: TimeInterval = 0
    private var whisperEndpointSilence: TimeInterval = VoiceDictationManager.defaultEndpointSilenceSeconds

    // Pre-roll ring buffer (250ms @ 16 kHz mono Float32)
    private var preRoll = [Float](repeating: 0, count: preRollSampleCount)
    private var preRollWriteIndex: Int = 0
    private var preRollFilled: Int = 0

    // Whisper utterance accumulator (16 kHz mono PCM16)
    private var whisperPCM16: [Int16] = []

    // Resampler (recreated only when hardware format changes)
    private var converter: AVAudioConverter?
    private var converterSourceFormat: AVAudioFormat?
    private let targetFormat: AVAudioFormat = AVAudioFormat(
        commonFormat: .pcmFormatFloat32,
        sampleRate: targetSampleRate,
        channels: 1,
        interleaved: false
    )!

    struct TapOutput {
        var levelToPublish: CGFloat?
        var speechDetectedChanged: Bool?
        var updatedThreshold: Float?
        var whisperUtterancePCM16: [Int16]?
    }

    func setRequest(_ newRequest: SFSpeechAudioBufferRecognitionRequest?) {
        lock.lock()
        request = newRequest
        lock.unlock()
    }

    func setSpeakingTTS(_ speaking: Bool) {
        lock.lock()
        speakingTTS = speaking
        lock.unlock()
    }

    func setMuted(_ isMuted: Bool) {
        lock.lock()
        muted = isMuted
        if isMuted {
            inSpeech = false
            whisperPCM16.removeAll(keepingCapacity: true)
            clearPreRollLocked()
            lastPublishedLevel = 0
            lastPublishUptime = 0
        }
        lock.unlock()
    }

    func setWhisperMode(_ enabled: Bool, endpointSeconds: TimeInterval) {
        lock.lock()
        whisperMode = enabled
        whisperEndpointSilence = endpointSeconds
        if !enabled {
            whisperPCM16.removeAll(keepingCapacity: true)
        }
        lock.unlock()
    }

    func setEndpointSeconds(_ seconds: TimeInterval) {
        lock.lock()
        whisperEndpointSilence = seconds
        lock.unlock()
    }

    func setVADSensitivity(_ sensitivity: Float) {
        lock.lock()
        vadSensitivity = min(1.0, max(0.0, sensitivity))
        currentThreshold = VoiceDictationManager.computeAdaptiveVADThreshold(
            noiseFloorRMS: noiseFloorRMS,
            sensitivity: vadSensitivity
        )
        lock.unlock()
    }

    func setPushToTalkHeld(_ held: Bool) {
        lock.lock()
        pttHeld = held
        if held && !inSpeech {
            inSpeech = true
            lastSpeechUptime = ProcessInfo.processInfo.systemUptime
            flushPreRollLocked(now: lastSpeechUptime)
        }
        lock.unlock()
    }

    func takeWhisperUtterancePCM16() -> [Int16] {
        lock.lock()
        let out = whisperPCM16
        whisperPCM16.removeAll(keepingCapacity: true)
        inSpeech = false
        clearPreRollLocked()
        lock.unlock()
        return out
    }

    func resetUtteranceState() {
        lock.lock()
        inSpeech = false
        lastSpeechUptime = 0
        whisperPCM16.removeAll(keepingCapacity: true)
        clearPreRollLocked()
        lock.unlock()
    }

    func resetMetering() {
        lock.lock()
        lastPublishedLevel = 0
        lastPublishUptime = 0
        inSpeech = false
        lastSpeechUptime = 0
        whisperPCM16.removeAll(keepingCapacity: true)
        clearPreRollLocked()
        converter = nil
        converterSourceFormat = nil
        lock.unlock()
    }

    func processTapBuffer(_ buffer: AVAudioPCMBuffer, now: TimeInterval) -> TapOutput {
        var result = TapOutput()
        guard buffer.frameLength > 0 else { return result }

        // Convert hardware input format (e.g. 48 kHz stereo) -> crisp 16 kHz mono Float32.
        guard let monoBuffer = resampleTo16kMono(buffer),
              let channelData = monoBuffer.floatChannelData?[0] else {
            return result
        }

        let frameCount = Int(monoBuffer.frameLength)
        guard frameCount > 0 else { return result }

        var sumSquares: Float = 0
        for idx in 0..<frameCount {
            let s = channelData[idx]
            sumSquares += s * s
        }
        let rms = sqrt(sumSquares / Float(frameCount))

        lock.lock()
        defer { lock.unlock() }

        if muted {
            if inSpeech {
                inSpeech = false
                result.speechDetectedChanged = false
            }
            if lastPublishedLevel > 0 {
                lastPublishedLevel = 0
                lastPublishUptime = now
                result.levelToPublish = 0
            }
            return result
        }

        // Meter update (throttled ~30Hz with deadzone)
        let normalized = CGFloat(min(1.0, max(0.0, rms * 14.0)))
        let prevLevel = lastPublishedLevel
        let smoothed = prevLevel * 0.55 + normalized * 0.45
        let clampedLevel = smoothed < 0.004 ? 0 : smoothed
        if VoiceDictationManager.shouldDispatchAudioLevel(
            lastLevel: prevLevel,
            newLevel: clampedLevel,
            elapsed: now - lastPublishUptime
        ) {
            lastPublishedLevel = clampedLevel
            lastPublishUptime = now
            result.levelToPublish = clampedLevel
        }

        // Echo gate during local TTS playback (allows loud near-field barge-in).
        if VoiceDictationManager.shouldGateVoiceEnergy(rms: rms, isSpeakingTTS: speakingTTS) {
            return result
        }

        let wasInSpeech = inSpeech
        // Update rolling ambient noise floor only when below active speech energy.
        if !inSpeech || rms < currentThreshold * 1.15 {
            let alpha: Float = rms < noiseFloorRMS ? 0.08 : 0.025
            noiseFloorRMS = max(0.0005, min(0.08, noiseFloorRMS * (1.0 - alpha) + rms * alpha))
            currentThreshold = VoiceDictationManager.computeAdaptiveVADThreshold(
                noiseFloorRMS: noiseFloorRMS,
                sensitivity: vadSensitivity
            )
            if now - lastThresholdPublishUptime >= 0.4 {
                lastThresholdPublishUptime = now
                result.updatedThreshold = currentThreshold
            }
        }

        let isEnergyAboveThreshold = rms >= currentThreshold
        let samplesPtr = UnsafeBufferPointer(start: channelData, count: frameCount)

        if pttHeld {
            inSpeech = true
            lastSpeechUptime = now
            if !wasInSpeech {
                flushPreRollLocked(now: now)
                result.speechDetectedChanged = true
            }
            appendActiveSamplesLocked(buffer: monoBuffer, samples: samplesPtr)
            return result
        }

        if isEnergyAboveThreshold {
            lastSpeechUptime = now
            if !inSpeech {
                inSpeech = true
                // Flush the ~250ms pre-roll ring buffer so opening consonants are NEVER clipped!
                flushPreRollLocked(now: now)
                result.speechDetectedChanged = true
            }
            appendActiveSamplesLocked(buffer: monoBuffer, samples: samplesPtr)
            return result
        }

        if inSpeech {
            let silenceElapsed = now - lastSpeechUptime
            // Keep feeding audio through natural mid-sentence pauses and breaths so neither
            // Apple Speech nor Whisper chops sentences in half.
            let keepAliveWindow = max(Self.hangoverSeconds, whisperEndpointSilence)
            if silenceElapsed < keepAliveWindow {
                // Keep feeding frames during hangover / natural pause so words aren't chopped.
                appendActiveSamplesLocked(buffer: monoBuffer, samples: samplesPtr)
            } else {
                inSpeech = false
                result.speechDetectedChanged = false
                if whisperMode && !whisperPCM16.isEmpty {
                    result.whisperUtterancePCM16 = whisperPCM16
                    whisperPCM16.removeAll(keepingCapacity: true)
                    clearPreRollLocked()
                }
            }
            return result
        }

        // Pure idle silence/room hum: update 250ms pre-roll ring buffer and skip feeding recognizer!
        pushPreRollLocked(samples: samplesPtr)
        return result
    }

    private func appendActiveSamplesLocked(buffer: AVAudioPCMBuffer, samples: UnsafeBufferPointer<Float>) {
        if let req = request {
            req.append(buffer)
        }
        if whisperMode {
            let remaining = Self.maxWhisperSamples - whisperPCM16.count
            if remaining > 0 {
                let toCopy = min(remaining, samples.count)
                whisperPCM16.reserveCapacity(whisperPCM16.count + toCopy)
                for i in 0..<toCopy {
                    let s = max(-1.0, min(1.0, samples[i]))
                    whisperPCM16.append(Int16((s * 32767.0).rounded()))
                }
            }
        }
    }

    private func pushPreRollLocked(samples: UnsafeBufferPointer<Float>) {
        let cap = Self.preRollSampleCount
        for s in samples {
            preRoll[preRollWriteIndex] = s
            preRollWriteIndex = (preRollWriteIndex + 1) % cap
            if preRollFilled < cap {
                preRollFilled += 1
            }
        }
    }

    private func clearPreRollLocked() {
        preRollWriteIndex = 0
        preRollFilled = 0
    }

    private func flushPreRollLocked(now: TimeInterval) {
        _ = now
        guard preRollFilled > 0 else { return }
        let cap = Self.preRollSampleCount
        let count = preRollFilled
        let start = (preRollWriteIndex - count + cap) % cap

        if let req = request,
           let preBuffer = AVAudioPCMBuffer(
               pcmFormat: targetFormat,
               frameCapacity: AVAudioFrameCount(count)
           ),
           let dst = preBuffer.floatChannelData?[0] {
            preBuffer.frameLength = AVAudioFrameCount(count)
            for i in 0..<count {
                dst[i] = preRoll[(start + i) % cap]
            }
            req.append(preBuffer)
        }

        if whisperMode {
            whisperPCM16.reserveCapacity(whisperPCM16.count + count)
            for i in 0..<count {
                let s = max(-1.0, min(1.0, preRoll[(start + i) % cap]))
                whisperPCM16.append(Int16((s * 32767.0).rounded()))
            }
        }

        clearPreRollLocked()
    }

    private func resampleTo16kMono(_ input: AVAudioPCMBuffer) -> AVAudioPCMBuffer? {
        let srcFormat = input.format
        if srcFormat.sampleRate == Self.targetSampleRate
            && srcFormat.channelCount == 1
            && srcFormat.commonFormat == .pcmFormatFloat32
            && !srcFormat.isInterleaved {
            return input
        }

        lock.lock()
        let activeConverter: AVAudioConverter?
        if let existing = converter,
           let existingFmt = converterSourceFormat,
           existingFmt == srcFormat {
            activeConverter = existing
        } else {
            let created = AVAudioConverter(from: srcFormat, to: targetFormat)
            created?.sampleRateConverterQuality = .max
            converter = created
            converterSourceFormat = srcFormat
            activeConverter = created
        }
        lock.unlock()

        guard let activeConverter else { return nil }
        let ratio = Self.targetSampleRate / max(1.0, srcFormat.sampleRate)
        let estimatedFrames = AVAudioFrameCount(ceil(Double(input.frameLength) * ratio)) + 16
        guard let output = AVAudioPCMBuffer(pcmFormat: targetFormat, frameCapacity: max(1, estimatedFrames)) else {
            return nil
        }

        var error: NSError?
        var providedInput = false
        let status = activeConverter.convert(to: output, error: &error) { _, outStatus in
            if providedInput {
                outStatus.pointee = .noDataNow
                return nil
            }
            providedInput = true
            outStatus.pointee = .haveData
            return input
        }
        if status == .error || error != nil {
            return nil
        }
        return output
    }
}

// MARK: - VoiceDictationManager

/// Enterprise macOS push-to-talk & Wingman hands-free continuous dictation engine:
/// - Real `AVAudioConverter` 16 kHz mono resampling
/// - Adaptive noise-floor VAD with 250ms pre-roll ring buffer (never clips opening consonants)
/// - Configurable natural endpointing (`0.85s` default, `0.28s` fast-path for short interrupts)
/// - Apple Speech Enhanced (`addsPunctuation`, `.dictation` hint, dynamic contextual vocabulary)
///   with automatic On-Device fallback
/// - Pluggable Cloud/Local Whisper WAV transcription with transparent Apple Speech fallback
/// - Per-engine CoreAudio microphone selection (never hijacks system-wide default mic)
@MainActor
public final class VoiceDictationManager: ObservableObject {
    public nonisolated static let defaultEndpointSilenceSeconds: TimeInterval = 1.90
    public nonisolated static let minEndpointSilenceSeconds: TimeInterval = 0.60
    public nonisolated static let maxEndpointSilenceSeconds: TimeInterval = 3.50

    @Published public private(set) var isListening: Bool = false
    @Published public private(set) var isContinuousSession: Bool = false
    @Published public private(set) var audioLevel: CGFloat = 0
    @Published public private(set) var errorMessage: String?

    @Published public private(set) var partialTranscript: String = ""
    @Published public private(set) var finalTranscript: String = ""
    @Published public private(set) var isMuted: Bool = false
    @Published public private(set) var isSpeechDetected: Bool = false
    @Published public private(set) var isPushToTalkActive: Bool = false
    @Published public private(set) var isTranscribing: Bool = false
    @Published public private(set) var availableMicrophones: [AudioInputDevice] = []
    @Published public var selectedMicrophoneID: String? = nil {
        didSet {
            guard selectedMicrophoneID != oldValue else { return }
            if isListening && isContinuousSession {
                restartCapturePreservingSession()
            }
        }
    }
    @Published public var inputMode: WingmanInputMode = .handsFree
    @Published public var sttEngine: WingmanSTTEngine = .appleEnhanced {
        didSet {
            guard sttEngine != oldValue else { return }
            activeFallbackEngine = nil
            activeEngineLabel = sttEngine.shortLabel
            activeBox.setWhisperMode(sttEngine.isWhisper, endpointSeconds: endpointSilenceSeconds)
            if isListening && isContinuousSession {
                rolloverContinuousRecognition()
            }
        }
    }
    @Published public private(set) var activeEngineLabel: String = "Enhanced"
    @Published public private(set) var lastLatencyMs: Int? = nil
    @Published public var endpointSilenceSeconds: TimeInterval = VoiceDictationManager.defaultEndpointSilenceSeconds {
        didSet {
            let clamped = Self.clampEndpointSilence(endpointSilenceSeconds)
            if clamped != endpointSilenceSeconds {
                endpointSilenceSeconds = clamped
                return
            }
            activeBox.setEndpointSeconds(clamped)
            if activeSilenceSeconds != nil {
                activeSilenceSeconds = clamped
            }
        }
    }
    @Published public var vadThreshold: Float = 0.014
    @Published public var vadSensitivity: Float = 0.55 {
        didSet {
            let clamped = min(1.0, max(0.0, vadSensitivity))
            if clamped != vadSensitivity {
                vadSensitivity = clamped
                return
            }
            activeBox.setVADSensitivity(clamped)
            vadThreshold = Self.computeAdaptiveVADThreshold(noiseFloorRMS: 0.004, sensitivity: clamped)
        }
    }
    @Published public var contextualVocabulary: [String] = []

    /// Pluggable async Whisper transcriber `(wavData, filename) -> transcript`.
    /// Route through daemon Keychain secrets (Cloud Whisper) or local HTTP/CLI (Local Whisper).
    public var sttTranscribeHandler: ((Data, String) async throws -> String)?
    /// Optional real-time partial transcript observer (called alongside `onUpdate`).
    public var onPartialTranscript: ((String) -> Void)?

    private let audioEngine = AVAudioEngine()
    private let activeBox = ActiveAudioCaptureBox()
    private var recognitionRequest: SFSpeechAudioBufferRecognitionRequest?
    private var recognitionTask: SFSpeechRecognitionTask?
    private var speechRecognizer: SFSpeechRecognizer?
    private var activeFallbackEngine: WingmanSTTEngine?
    private var enhancedRetryAttempted: Bool = false

    private var baseDraft: String = ""
    private var latestTranscript: String = ""
    private var silenceTimer: Timer?
    private var rolloverGeneration: UInt64 = 0
    private var submittedCurrentUtterance: Bool = false
    private var configChangeObserver: NSObjectProtocol?
    private var speechStartClock: ContinuousClock.Instant?

    private var activeSilenceSeconds: TimeInterval?
    private var activeOnUpdate: ((String) -> Void)?
    private var activeOnAutoSubmit: ((String) -> Void)?
    private var activeOnStateChange: ((Bool) -> Void)?

    public init() {
        speechRecognizer = Self.makePreferredRecognizer()
        refreshAvailableMicrophones()
        activeEngineLabel = sttEngine.shortLabel
        activeBox.setVADSensitivity(vadSensitivity)
        activeBox.setEndpointSeconds(endpointSilenceSeconds)
    }

    // MARK: - Pure Static Helpers (Unit-Testable)

    private static func makePreferredRecognizer() -> SFSpeechRecognizer? {
        if let local = SFSpeechRecognizer(locale: Locale.current), local.isAvailable {
            return local
        }
        return SFSpeechRecognizer(locale: Locale(identifier: "en-US")) ?? SFSpeechRecognizer()
    }

    public nonisolated static func clampEndpointSilence(_ seconds: TimeInterval) -> TimeInterval {
        guard seconds.isFinite else { return defaultEndpointSilenceSeconds }
        return min(maxEndpointSilenceSeconds, max(minEndpointSilenceSeconds, seconds))
    }

    /// Converts normalized mono Float32 samples `[-1, 1]` to little-endian PCM16.
    public nonisolated static func float32ToPCM16(_ samples: [Float]) -> [Int16] {
        samples.map { sample in
            let clamped = max(-1.0, min(1.0, sample))
            return Int16((clamped * 32767.0).rounded())
        }
    }

    /// Encodes mono 16-bit PCM samples as a standard 44-byte RIFF/WAVE file for Whisper endpoints.
    public nonisolated static func encodeWAV(pcm16: [Int16], sampleRate: Int = 16_000) -> Data {
        let safeRate = UInt32(max(8_000, sampleRate))
        let channels: UInt16 = 1
        let bitsPerSample: UInt16 = 16
        let byteRate = safeRate * UInt32(channels) * UInt32(bitsPerSample / 8)
        let blockAlign = channels * (bitsPerSample / 8)
        let dataSize = UInt32(pcm16.count * 2)
        let riffSize = 36 &+ dataSize

        var data = Data()
        data.reserveCapacity(44 + Int(dataSize))

        func appendASCII(_ str: String) {
            data.append(contentsOf: str.utf8)
        }
        func appendLE<T: FixedWidthInteger>(_ value: T) {
            var le = value.littleEndian
            withUnsafeBytes(of: &le) { data.append(contentsOf: $0) }
        }

        appendASCII("RIFF")
        appendLE(riffSize)
        appendASCII("WAVE")
        appendASCII("fmt ")
        appendLE(UInt32(16)) // PCM fmt chunk size
        appendLE(UInt16(1))  // PCM format tag
        appendLE(channels)
        appendLE(safeRate)
        appendLE(byteRate)
        appendLE(blockAlign)
        appendLE(bitsPerSample)
        appendASCII("data")
        appendLE(dataSize)

        pcm16.withUnsafeBufferPointer { buf in
            if let base = buf.baseAddress, buf.count > 0 {
                data.append(UnsafeBufferPointer(
                    start: UnsafeRawPointer(base).assumingMemoryBound(to: UInt8.self),
                    count: buf.count * 2
                ))
            }
        }
        return data
    }

    /// Computes an adaptive VAD RMS threshold from the live ambient noise floor and user sensitivity
    /// (`0.0` = strict/noisy room, `1.0` = very sensitive/quiet room).
    public nonisolated static func computeAdaptiveVADThreshold(
        noiseFloorRMS: Float,
        sensitivity: Float = 0.55
    ) -> Float {
        let clampedFloor = max(0.0005, min(0.08, noiseFloorRMS))
        let clampedSens = max(0.0, min(1.0, sensitivity))
        // Higher sensitivity lowers multiplier and margin above noise floor.
        let multiplier: Float = 3.2 - clampedSens * 1.4 // 3.2x .. 1.8x
        let margin: Float = 0.012 - clampedSens * 0.006 // 0.012 .. 0.006
        let raw = max(clampedFloor * multiplier, clampedFloor + margin)
        return max(0.007, min(0.085, raw))
    }

    /// Builds deduplicated contextual vocabulary hints for Apple Speech (`contextualStrings`)
    /// combining Soteria/Wingman core terms, running macOS app names, and user-provided entries.
    public nonisolated static func buildContextualVocabulary(
        extra: [String] = [],
        runningAppNames: [String] = []
    ) -> [String] {
        let coreTerms: [String] = [
            "Soteria", "Wingman", "Antigravity", "icon", "Problem Reporter",
            "GitHub", "Xcode", "VS Code", "TypeScript", "SwiftUI", "Rust",
            "Cargo", "OpenAI", "Sky", "Gemini", "Claude", "OpenRouter",
            "Whisper", "pull request", "commit", "screenshot", "menu bar",
            "popover", "dropdown", "scroll down", "scroll up",
            "double click", "right click"
        ]
        var seen = Set<String>()
        var result: [String] = []
        result.reserveCapacity(coreTerms.count + runningAppNames.count + extra.count)

        for item in extra + runningAppNames + coreTerms {
            let trimmed = item.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !trimmed.isEmpty, trimmed.count <= 64 else { continue }
            let key = trimmed.lowercased()
            if seen.insert(key).inserted {
                result.append(trimmed)
                if result.count >= 100 { break }
            }
        }
        return result
    }

    /// Updates whether local TTS is currently speaking so the audio tap can suppress self-echo
    /// while still permitting high-energy user barge-in.
    public func setLocalTTSSpeaking(_ speaking: Bool) {
        activeBox.setSpeakingTTS(speaking)
    }

    /// Returns `true` when audio energy should be gated (suppressed) to prevent self-echo during
    /// local TTS playback. High-energy user speech still barges through.
    public nonisolated static func shouldGateVoiceEnergy(rms: Float, isSpeakingTTS: Bool) -> Bool {
        if isSpeakingTTS {
            // Require clearly louder near-field speech to barge in over local TTS output.
            return rms < 0.085
        }
        return false
    }

    /// Detects standalone backchannel / filler utterances (`"yeah"`, `"ok"`, `"um"`, `"hmm"`, etc.)
    /// so continuous voice listening silently ignores them instead of sending stray steers or turns.
    public nonisolated static func isBackchannelFiller(_ text: String) -> Bool {
        let normalized = text
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .lowercased()
            .trimmingCharacters(in: CharacterSet.punctuationCharacters.union(.whitespaces))
        switch normalized {
        case "", "yeah", "yes", "yep", "yup", "ok", "okay", "uh", "um", "umm",
             "hmm", "hm", "mhm", "uh-huh", "nice", "cool", "alright", "all right", "right":
            return true
        default:
            return false
        }
    }

    /// Detects short 1–2 word deterministic interrupt commands so they endpoint faster (~280–300ms).
    public nonisolated static func isShortInterruptPhrase(_ text: String) -> Bool {
        let normalized = text
            .trimmingCharacters(in: .whitespacesAndNewlines)
            .lowercased()
            .trimmingCharacters(in: CharacterSet.punctuationCharacters.union(.whitespaces))
        switch normalized {
        case "stop", "wait", "pause", "cancel", "resume", "abort", "continue",
             "hold on", "hang on", "stop that", "never mind", "nevermind",
             "keep going", "go ahead":
            return true
        default:
            return false
        }
    }

    /// Computes trailing-silence endpoint duration: ~280ms for short interrupts, otherwise
    /// `defaultSeconds` (`0.85s` default for natural continuous speech).
    public nonisolated static func silenceEndpointDuration(
        for transcript: String,
        defaultSeconds: TimeInterval
    ) -> TimeInterval {
        if isShortInterruptPhrase(transcript) {
            return min(defaultSeconds, 0.28)
        }
        return defaultSeconds
    }

    /// Single-flush gate helper preventing duplicate submissions when `isFinal` races the silence timer.
    public nonisolated static func shouldFlushFinalizedUtterance(
        isFinal: Bool,
        alreadySubmitted: Bool,
        transcript: String
    ) -> Bool {
        guard isFinal, !alreadySubmitted else { return false }
        let trimmed = transcript.trimmingCharacters(in: .whitespacesAndNewlines)
        return !trimmed.isEmpty && !isBackchannelFiller(trimmed)
    }

    /// Test hook exercising the instance `submittedCurrentUtterance` single-flush guard.
    public func claimSingleUtteranceFlushForTesting(transcript: String, isFinal: Bool) -> Bool {
        guard Self.shouldFlushFinalizedUtterance(
            isFinal: isFinal,
            alreadySubmitted: submittedCurrentUtterance,
            transcript: transcript
        ) else { return false }
        submittedCurrentUtterance = true
        return true
    }

    public func resetUtteranceFlushForTesting() {
        submittedCurrentUtterance = false
    }

    /// Suppresses redundant MainActor meter updates during silence while keeping speech reactive
    /// at ~30Hz and guaranteeing clean decay back to zero.
    public nonisolated static func shouldDispatchAudioLevel(
        lastLevel: CGFloat,
        newLevel: CGFloat,
        elapsed: TimeInterval
    ) -> Bool {
        if newLevel == 0 && lastLevel > 0 {
            return true
        }
        if abs(newLevel - lastLevel) < 0.015 {
            return false
        }
        return elapsed >= 0.032
    }

    // MARK: - Microphone Enumeration & Per-Engine Selection

    public func refreshAvailableMicrophones() {
        let defaultUID = Self.defaultCoreAudioInputDeviceUID()
        let deviceTypes: [AVCaptureDevice.DeviceType]
        if #available(macOS 14.0, *) {
            deviceTypes = [.microphone, .external]
        } else {
            deviceTypes = [.builtInMicrophone, .externalUnknown]
        }
        let session = AVCaptureDevice.DiscoverySession(
            deviceTypes: deviceTypes,
            mediaType: .audio,
            position: .unspecified
        )
        let items = session.devices.map { dev in
            AudioInputDevice(
                id: dev.uniqueID,
                name: dev.localizedName,
                isDefault: defaultUID != nil && dev.uniqueID == defaultUID
            )
        }
        availableMicrophones = items.sorted { lhs, rhs in
            if lhs.isDefault != rhs.isDefault { return lhs.isDefault }
            return lhs.name.localizedCaseInsensitiveCompare(rhs.name) == .orderedAscending
        }
    }

    public func selectMicrophone(id: String?) {
        let normalized = id?.trimmingCharacters(in: .whitespacesAndNewlines)
        selectedMicrophoneID = (normalized?.isEmpty == false) ? normalized : nil
    }

    private nonisolated static func defaultCoreAudioInputDeviceUID() -> String? {
        var deviceID = AudioDeviceID(kAudioObjectUnknown)
        var size = UInt32(MemoryLayout<AudioDeviceID>.size)
        var addr = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyDefaultInputDevice,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        guard AudioObjectGetPropertyData(
            AudioObjectID(kAudioObjectSystemObject),
            &addr,
            0,
            nil,
            &size,
            &deviceID
        ) == noErr, deviceID != kAudioObjectUnknown else {
            return nil
        }
        return deviceUID(for: deviceID)
    }

    private nonisolated static func deviceUID(for deviceID: AudioDeviceID) -> String? {
        var uid: CFString = "" as CFString
        var size = UInt32(MemoryLayout<CFString>.size)
        var addr = AudioObjectPropertyAddress(
            mSelector: kAudioDevicePropertyDeviceUID,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        let status = withUnsafeMutablePointer(to: &uid) { ptr in
            AudioObjectGetPropertyData(deviceID, &addr, 0, nil, &size, ptr)
        }
        return status == noErr ? (uid as String) : nil
    }

    private nonisolated static func coreAudioDeviceID(forUID targetUID: String) -> AudioDeviceID? {
        var addr = AudioObjectPropertyAddress(
            mSelector: kAudioHardwarePropertyDevices,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain
        )
        var dataSize: UInt32 = 0
        guard AudioObjectGetPropertyDataSize(
            AudioObjectID(kAudioObjectSystemObject),
            &addr,
            0,
            nil,
            &dataSize
        ) == noErr, dataSize > 0 else {
            return nil
        }
        let count = Int(dataSize) / MemoryLayout<AudioDeviceID>.size
        var devices = [AudioDeviceID](repeating: 0, count: count)
        guard AudioObjectGetPropertyData(
            AudioObjectID(kAudioObjectSystemObject),
            &addr,
            0,
            nil,
            &dataSize,
            &devices
        ) == noErr else {
            return nil
        }
        for dev in devices where deviceUID(for: dev) == targetUID {
            return dev
        }
        return nil
    }

    private func applySelectedMicrophoneToAudioEngine() {
        guard let targetUID = selectedMicrophoneID,
              !targetUID.isEmpty,
              let devID = Self.coreAudioDeviceID(forUID: targetUID),
              let audioUnit = audioEngine.inputNode.audioUnit else {
            return
        }
        var mutableDevID = devID
        let status = AudioUnitSetProperty(
            audioUnit,
            kAudioOutputUnitProperty_CurrentDevice,
            kAudioUnitScope_Global,
            0,
            &mutableDevID,
            UInt32(MemoryLayout<AudioDeviceID>.size)
        )
        if status != noErr {
            NSLog("Soteria VoiceDictationManager: could not select microphone %@ (OSStatus %d)", targetUID, status)
        }
    }

    // MARK: - Live Controls

    public func setMuted(_ muted: Bool) {
        isMuted = muted
        activeBox.setMuted(muted)
        if muted {
            isSpeechDetected = false
            audioLevel = 0
            silenceTimer?.invalidate()
            silenceTimer = nil
            partialTranscript = ""
            latestTranscript = ""
            baseDraft = ""
        }
    }

    public func setEndpointSilenceSeconds(_ seconds: TimeInterval) {
        endpointSilenceSeconds = Self.clampEndpointSilence(seconds)
    }

    public func discardCurrentUtterance() {
        silenceTimer?.invalidate()
        silenceTimer = nil
        submittedCurrentUtterance = false
        baseDraft = ""
        latestTranscript = ""
        partialTranscript = ""
        isSpeechDetected = false
        activeBox.resetUtteranceState()
        if isListening && !effectiveEngine.isWhisper, let recognizer = speechRecognizer, recognizer.isAvailable {
            startRecognitionTask(recognizer: recognizer)
        }
    }

    public func pushToTalkBegan() {
        guard !isMuted else { return }
        isPushToTalkActive = true
        activeBox.setPushToTalkHeld(true)
        if !isListening,
           let onUpdate = activeOnUpdate {
            start(
                currentDraft: baseDraft,
                silenceAutoSubmitSeconds: nil,
                continuous: true,
                onUpdate: onUpdate,
                onAutoSubmit: activeOnAutoSubmit,
                onStateChange: activeOnStateChange
            )
        }
    }

    public func pushToTalkEnded() {
        guard isPushToTalkActive else { return }
        isPushToTalkActive = false
        activeBox.setPushToTalkHeld(false)
        guard isListening else { return }

        if effectiveEngine.isWhisper {
            let pcm = activeBox.takeWhisperUtterancePCM16()
            if pcm.count >= 1_600 { // >= 100ms
                submitWhisperPCM16(pcm)
            }
            return
        }

        // Flush Apple Speech immediately upon PTT key release.
        let snapshot = latestTranscript.trimmingCharacters(in: .whitespacesAndNewlines)
        recognitionRequest?.endAudio()
        if !snapshot.isEmpty, !submittedCurrentUtterance, let onAutoSubmit = activeOnAutoSubmit {
            submittedCurrentUtterance = true
            finalTranscript = snapshot
            partialTranscript = ""
            baseDraft = ""
            latestTranscript = ""
            if isContinuousSession {
                rolloverContinuousRecognition()
            } else {
                stop(onStateChange: activeOnStateChange)
            }
            if !Self.isBackchannelFiller(snapshot) {
                onAutoSubmit(snapshot)
            }
        }
    }

    private var effectiveEngine: WingmanSTTEngine {
        activeFallbackEngine ?? sttEngine
    }

    // MARK: - Permissions & Lifecycle

    public func toggle(
        currentDraft: String,
        silenceAutoSubmitSeconds: TimeInterval? = nil,
        continuous: Bool = false,
        onUpdate: @escaping (String) -> Void,
        onAutoSubmit: ((String) -> Void)? = nil,
        onStateChange: ((Bool) -> Void)? = nil
    ) {
        if isListening {
            stop(onStateChange: onStateChange)
            return
        }
        start(
            currentDraft: currentDraft,
            silenceAutoSubmitSeconds: silenceAutoSubmitSeconds,
            continuous: continuous,
            onUpdate: onUpdate,
            onAutoSubmit: onAutoSubmit,
            onStateChange: onStateChange
        )
    }

    public enum VoicePermissionOutcome: Equatable {
        case ready
        case requestMicrophone
        case requestSpeechRecognition
        case blocked(message: String)
    }

    /// Evaluates real Microphone and Speech Recognition authorization statuses independently.
    /// Never prompts for Microphone when `micStatus == .authorized`, and never blames
    /// Microphone permission when only Speech Recognition is missing.
    public nonisolated static func evaluatePermissions(
        micStatus: AVAuthorizationStatus,
        speechStatus: SFSpeechRecognizerAuthorizationStatus
    ) -> VoicePermissionOutcome {
        switch micStatus {
        case .notDetermined:
            return .requestMicrophone
        case .denied, .restricted:
            return .blocked(
                message: "Microphone access is off. Enable Soteria in System Settings → Privacy & Security → Microphone."
            )
        case .authorized:
            break
        @unknown default:
            return .blocked(message: "Microphone authorization status is unavailable.")
        }

        switch speechStatus {
        case .authorized:
            return .ready
        case .notDetermined:
            return .requestSpeechRecognition
        case .denied, .restricted:
            return .blocked(
                message: "Speech Recognition is off. Enable Soteria in System Settings → Privacy & Security → Speech Recognition."
            )
        @unknown default:
            return .blocked(message: "Speech Recognition authorization status is unavailable.")
        }
    }

    /// Starts dictation. When `continuous` is `true`, `AVAudioEngine` stays hot across completed
    /// utterances and task executions until `stop()` is explicitly called.
    public func start(
        currentDraft: String,
        silenceAutoSubmitSeconds: TimeInterval? = nil,
        continuous: Bool = false,
        onUpdate: @escaping (String) -> Void,
        onAutoSubmit: ((String) -> Void)? = nil,
        onStateChange: ((Bool) -> Void)? = nil
    ) {
        errorMessage = nil
        baseDraft = currentDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        latestTranscript = baseDraft
        partialTranscript = ""
        activeFallbackEngine = nil
        enhancedRetryAttempted = false

        let resolvedSilence: TimeInterval? = {
            if inputMode == .pushToTalk { return nil }
            if let s = silenceAutoSubmitSeconds, s > 0 {
                // Honor explicit longer delays while preventing legacy aggressive cutoffs (< endpointSilenceSeconds).
                return Self.clampEndpointSilence(max(s, endpointSilenceSeconds))
            }
            return continuous ? endpointSilenceSeconds : nil
        }()

        let micStatus = AVCaptureDevice.authorizationStatus(for: .audio)
        let speechStatus = SFSpeechRecognizer.authorizationStatus()

        // Whisper modes only require Microphone permission if a transcriber handler is wired.
        if sttEngine.isWhisper && sttTranscribeHandler != nil {
            switch micStatus {
            case .authorized:
                beginCapture(
                    silenceAutoSubmitSeconds: resolvedSilence,
                    continuous: continuous,
                    onUpdate: onUpdate,
                    onAutoSubmit: onAutoSubmit,
                    onStateChange: onStateChange
                )
                return
            case .notDetermined:
                AVCaptureDevice.requestAccess(for: .audio) { [weak self] micAllowed in
                    Task { @MainActor [weak self] in
                        guard let self else { return }
                        guard micAllowed else {
                            self.errorMessage = "Microphone access was denied. Enable Soteria in System Settings → Privacy & Security → Microphone."
                            onStateChange?(false)
                            return
                        }
                        self.start(
                            currentDraft: currentDraft,
                            silenceAutoSubmitSeconds: silenceAutoSubmitSeconds,
                            continuous: continuous,
                            onUpdate: onUpdate,
                            onAutoSubmit: onAutoSubmit,
                            onStateChange: onStateChange
                        )
                    }
                }
                return
            case .denied, .restricted:
                errorMessage = "Microphone access is off. Enable Soteria in System Settings → Privacy & Security → Microphone."
                onStateChange?(false)
                return
            @unknown default:
                errorMessage = "Microphone authorization status is unavailable."
                onStateChange?(false)
                return
            }
        }

        switch Self.evaluatePermissions(micStatus: micStatus, speechStatus: speechStatus) {
        case .ready:
            beginCapture(
                silenceAutoSubmitSeconds: resolvedSilence,
                continuous: continuous,
                onUpdate: onUpdate,
                onAutoSubmit: onAutoSubmit,
                onStateChange: onStateChange
            )
        case .requestMicrophone:
            AVCaptureDevice.requestAccess(for: .audio) { [weak self] micAllowed in
                Task { @MainActor [weak self] in
                    guard let self else { return }
                    guard micAllowed else {
                        self.errorMessage = "Microphone access was denied. Enable Soteria in System Settings → Privacy & Security → Microphone."
                        onStateChange?(false)
                        return
                    }
                    self.start(
                        currentDraft: currentDraft,
                        silenceAutoSubmitSeconds: silenceAutoSubmitSeconds,
                        continuous: continuous,
                        onUpdate: onUpdate,
                        onAutoSubmit: onAutoSubmit,
                        onStateChange: onStateChange
                    )
                }
            }
        case .requestSpeechRecognition:
            SFSpeechRecognizer.requestAuthorization { [weak self] authStatus in
                Task { @MainActor [weak self] in
                    guard let self else { return }
                    guard authStatus == .authorized else {
                        self.errorMessage = "Speech Recognition is off. Enable Soteria in System Settings → Privacy & Security → Speech Recognition."
                        onStateChange?(false)
                        return
                    }
                    self.beginCapture(
                        silenceAutoSubmitSeconds: resolvedSilence,
                        continuous: continuous,
                        onUpdate: onUpdate,
                        onAutoSubmit: onAutoSubmit,
                        onStateChange: onStateChange
                    )
                }
            }
        case .blocked(let message):
            self.errorMessage = message
            onStateChange?(false)
        }
    }

    private func restartCapturePreservingSession() {
        guard let onUpdate = activeOnUpdate else { return }
        let silence = activeSilenceSeconds
        let continuous = isContinuousSession
        let onAutoSubmit = activeOnAutoSubmit
        let onStateChange = activeOnStateChange
        beginCapture(
            silenceAutoSubmitSeconds: silence,
            continuous: continuous,
            onUpdate: onUpdate,
            onAutoSubmit: onAutoSubmit,
            onStateChange: onStateChange
        )
    }

    private func beginCapture(
        silenceAutoSubmitSeconds: TimeInterval?,
        continuous: Bool,
        onUpdate: @escaping (String) -> Void,
        onAutoSubmit: ((String) -> Void)?,
        onStateChange: ((Bool) -> Void)?
    ) {
        stop(onStateChange: nil)

        // If Whisper selected without a configured handler, gracefully fall back to Apple Speech.
        if sttEngine.isWhisper && sttTranscribeHandler == nil {
            activeFallbackEngine = .appleEnhanced
            activeEngineLabel = "Enhanced (fallback)"
            errorMessage = "\(sttEngine.label) is not configured — using Apple Enhanced."
        } else {
            activeFallbackEngine = nil
            activeEngineLabel = sttEngine.shortLabel
        }

        if !effectiveEngine.isWhisper {
            speechRecognizer = speechRecognizer ?? Self.makePreferredRecognizer()
            guard let recognizer = speechRecognizer, recognizer.isAvailable else {
                errorMessage = "Speech recognition is temporarily unavailable."
                onStateChange?(false)
                return
            }
        }

        isContinuousSession = continuous
        activeSilenceSeconds = silenceAutoSubmitSeconds
        activeOnUpdate = onUpdate
        activeOnAutoSubmit = onAutoSubmit
        activeOnStateChange = onStateChange

        activeBox.setMuted(isMuted)
        activeBox.setWhisperMode(
            effectiveEngine.isWhisper,
            endpointSeconds: silenceAutoSubmitSeconds ?? endpointSilenceSeconds
        )
        activeBox.setVADSensitivity(vadSensitivity)
        activeBox.setPushToTalkHeld(isPushToTalkActive)

        // Apply per-engine microphone selection (never modifies system default input device).
        applySelectedMicrophoneToAudioEngine()

        let inputNode = audioEngine.inputNode
        let format = inputNode.outputFormat(forBus: 0)
        guard format.sampleRate > 0 && format.channelCount > 0 else {
            audioEngine.reset()
            stop(onStateChange: onStateChange)
            errorMessage = "No active audio input device detected. Check your macOS Sound input settings."
            return
        }

        if let observer = configChangeObserver {
            NotificationCenter.default.removeObserver(observer)
            configChangeObserver = nil
        }
        configChangeObserver = NotificationCenter.default.addObserver(
            forName: .AVAudioEngineConfigurationChange,
            object: audioEngine,
            queue: .main
        ) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, self.isListening else { return }
                self.refreshAvailableMicrophones()
                if self.isContinuousSession {
                    self.restartCapturePreservingSession()
                } else {
                    self.stop(onStateChange: self.activeOnStateChange)
                }
            }
        }

        if !effectiveEngine.isWhisper, let recognizer = speechRecognizer {
            startRecognitionTask(recognizer: recognizer)
        }

        let box = activeBox
        inputNode.removeTap(onBus: 0)
        inputNode.installTap(onBus: 0, bufferSize: 1024, format: format) { [weak self] buffer, _ in
            let now = ProcessInfo.processInfo.systemUptime
            let out = box.processTapBuffer(buffer, now: now)
            if out.levelToPublish == nil && out.speechDetectedChanged == nil && out.updatedThreshold == nil && out.whisperUtterancePCM16 == nil {
                return
            }
            Task { @MainActor [weak self] in
                guard let self, self.isListening else { return }
                if let level = out.levelToPublish {
                    self.audioLevel = level
                }
                if let speech = out.speechDetectedChanged {
                    self.isSpeechDetected = speech
                    if speech {
                        self.speechStartClock = ContinuousClock.now
                        // User resumed speaking — cancel any pending auto-submit timer so we
                        // never chop a sentence mid-thought!
                        self.silenceTimer?.invalidate()
                        self.silenceTimer = nil
                    }
                }
                if let threshold = out.updatedThreshold {
                    self.vadThreshold = threshold
                }
                if let pcm = out.whisperUtterancePCM16 {
                    self.submitWhisperPCM16(pcm)
                }
            }
        }

        do {
            audioEngine.prepare()
            try audioEngine.start()
            isListening = true
            onStateChange?(true)
        } catch {
            audioEngine.reset()
            stop(onStateChange: onStateChange)
            NSLog("Soteria VoiceDictationManager AVAudioEngine start error (mic authorized): %@", error.localizedDescription)
            errorMessage = "Audio capture failed to start: \(error.localizedDescription)"
            return
        }
    }

    // MARK: - Whisper Utterance Transcription

    private func submitWhisperPCM16(_ pcm: [Int16]) {
        guard pcm.count >= 2_400 else { return } // Ignore tiny <150ms clicks/pops
        guard let handler = sttTranscribeHandler else {
            fallbackToAppleSpeech(reason: "\(sttEngine.label) handler unavailable")
            return
        }
        let wavData = Self.encodeWAV(pcm16: pcm, sampleRate: Int(ActiveAudioCaptureBox.targetSampleRate))
        let start = ContinuousClock.now
        let gen = rolloverGeneration
        isTranscribing = true
        partialTranscript = "Transcribing…"

        Task { @MainActor [weak self] in
            guard let self else { return }
            do {
                let text = try await handler(wavData, "utterance.wav")
                    .trimmingCharacters(in: .whitespacesAndNewlines)
                let d = start.duration(to: ContinuousClock.now)
                let ms = Double(d.components.seconds) * 1000.0 + Double(d.components.attoseconds) / 1_000_000_000_000_000.0
                self.lastLatencyMs = max(0, Int(ms.rounded()))
                self.isTranscribing = false
                guard self.rolloverGeneration == gen || self.isContinuousSession else { return }
                self.partialTranscript = ""
                guard !text.isEmpty, !Self.isBackchannelFiller(text) else { return }
                let combined = self.baseDraft.isEmpty ? text : "\(self.baseDraft) \(text)"
                self.finalTranscript = combined
                self.activeOnUpdate?(combined)
                if let onAutoSubmit = self.activeOnAutoSubmit {
                    self.baseDraft = ""
                    self.latestTranscript = ""
                    onAutoSubmit(combined)
                }
            } catch {
                self.isTranscribing = false
                self.partialTranscript = ""
                self.fallbackToAppleSpeech(reason: error.localizedDescription)
            }
        }
    }

    private func fallbackToAppleSpeech(reason: String) {
        activeFallbackEngine = .appleEnhanced
        activeEngineLabel = "Enhanced (fallback)"
        activeBox.setWhisperMode(false, endpointSeconds: endpointSilenceSeconds)
        errorMessage = "\(sttEngine.label) fell back to Apple Speech: \(reason)"
        speechRecognizer = speechRecognizer ?? Self.makePreferredRecognizer()
        if isListening, let recognizer = speechRecognizer, recognizer.isAvailable {
            startRecognitionTask(recognizer: recognizer)
        }
    }

    // MARK: - Apple Speech Recognition Task

    private func startRecognitionTask(recognizer: SFSpeechRecognizer) {
        rolloverGeneration &+= 1
        let generation = rolloverGeneration
        submittedCurrentUtterance = false

        recognitionRequest?.endAudio()
        recognitionTask?.cancel()
        recognitionTask = nil

        let request = SFSpeechAudioBufferRecognitionRequest()
        request.shouldReportPartialResults = true
        request.taskHint = .dictation
        if #available(macOS 13.0, *) {
            request.addsPunctuation = true
        }
        let runningApps = NSWorkspace.shared.runningApplications
            .compactMap { $0.localizedName }
            .filter { !$0.isEmpty }
        request.contextualStrings = Self.buildContextualVocabulary(
            extra: contextualVocabulary,
            runningAppNames: runningApps
        )

        let engine = effectiveEngine
        if engine == .appleOnDevice {
            if recognizer.supportsOnDeviceRecognition {
                request.requiresOnDeviceRecognition = true
            }
        } else {
            // Enhanced Apple Speech uses server-backed accuracy when available, falling back automatically.
            request.requiresOnDeviceRecognition = false
        }

        recognitionRequest = request
        activeBox.setRequest(request)

        recognitionTask = recognizer.recognitionTask(with: request) { [weak self] result, error in
            Task { @MainActor [weak self] in
                guard let self, self.isListening, self.rolloverGeneration == generation else { return }
                if let result {
                    let spoken = result.bestTranscription.formattedString
                    let combined = self.baseDraft.isEmpty ? spoken : "\(self.baseDraft) \(spoken)"
                    self.latestTranscript = combined
                    self.partialTranscript = combined
                    self.onPartialTranscript?(combined)
                    self.activeOnUpdate?(combined)
                    self.enhancedRetryAttempted = false

                    let trimmedSpoken = spoken.trimmingCharacters(in: .whitespacesAndNewlines)
                    if let silenceSeconds = self.activeSilenceSeconds,
                       let onAutoSubmit = self.activeOnAutoSubmit,
                       !trimmedSpoken.isEmpty,
                       !self.submittedCurrentUtterance,
                       !self.isPushToTalkActive {
                        let endpointDelay = Self.silenceEndpointDuration(
                            for: trimmedSpoken,
                            defaultSeconds: silenceSeconds
                        )
                        self.scheduleSilenceSubmit(
                            after: endpointDelay,
                            onAutoSubmit: onAutoSubmit
                        )
                    }
                }
                if let error {
                    // Automatic offline fallback from Enhanced -> On-Device on network/server failure.
                    if self.effectiveEngine == .appleEnhanced
                        && recognizer.supportsOnDeviceRecognition
                        && !self.enhancedRetryAttempted
                        && self.latestTranscript.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                        let nsErr = error as NSError
                        if nsErr.domain != "kAFAssistantErrorDomain" || nsErr.code != 1110 { // 1110 = no speech detected
                            self.enhancedRetryAttempted = true
                            self.activeFallbackEngine = .appleOnDevice
                            self.activeEngineLabel = "On-Device (fallback)"
                            self.rolloverContinuousRecognition()
                            return
                        }
                    }
                }
                if error != nil || result?.isFinal == true {
                    if self.isContinuousSession, self.audioEngine.isRunning {
                        // Flush a finalized non-filler utterance once if the silence timer had not yet fired.
                        if Self.shouldFlushFinalizedUtterance(
                            isFinal: result?.isFinal == true,
                            alreadySubmitted: self.submittedCurrentUtterance,
                            transcript: self.latestTranscript
                        ), let onAutoSubmit = self.activeOnAutoSubmit {
                            let finalPrompt = self.latestTranscript.trimmingCharacters(in: .whitespacesAndNewlines)
                            self.submittedCurrentUtterance = true
                            self.recordAppleLatencyIfAvailable()
                            self.finalTranscript = finalPrompt
                            self.partialTranscript = ""
                            self.silenceTimer?.invalidate()
                            self.silenceTimer = nil
                            self.baseDraft = ""
                            self.latestTranscript = ""
                            onAutoSubmit(finalPrompt)
                        }
                        // Roll over only the recognition task (e.g. Apple's ~60s task limit)
                        // without tearing down AVAudioEngine or pausing the live listener.
                        self.rolloverContinuousRecognition()
                    } else {
                        self.stop(onStateChange: self.activeOnStateChange)
                    }
                }
            }
        }
    }

    private func recordAppleLatencyIfAvailable() {
        if let start = speechStartClock {
            let d = start.duration(to: ContinuousClock.now)
            let ms = Double(d.components.seconds) * 1000.0 + Double(d.components.attoseconds) / 1_000_000_000_000_000.0
            lastLatencyMs = max(0, Int(ms.rounded()))
            speechStartClock = nil
        }
    }

    private func rolloverContinuousRecognition() {
        silenceTimer?.invalidate()
        silenceTimer = nil
        baseDraft = ""
        latestTranscript = ""
        partialTranscript = ""
        guard isContinuousSession, isListening, !effectiveEngine.isWhisper,
              let recognizer = speechRecognizer, recognizer.isAvailable else {
            return
        }
        Task { @MainActor [weak self] in
            try? await Task.sleep(nanoseconds: 40_000_000)
            guard let self, self.isContinuousSession, self.isListening, self.audioEngine.isRunning else { return }
            self.startRecognitionTask(recognizer: recognizer)
        }
    }

    private func scheduleSilenceSubmit(
        after seconds: TimeInterval,
        onAutoSubmit: @escaping (String) -> Void
    ) {
        silenceTimer?.invalidate()
        silenceTimer = Timer.scheduledTimer(withTimeInterval: seconds, repeats: false) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, self.isListening, !self.submittedCurrentUtterance else { return }
                // Never submit while live audio energy says the user is still speaking.
                if self.isSpeechDetected || self.isPushToTalkActive {
                    self.scheduleSilenceSubmit(after: max(seconds, 0.5), onAutoSubmit: onAutoSubmit)
                    return
                }
                self.submittedCurrentUtterance = true
                let finalPrompt = self.latestTranscript.trimmingCharacters(in: .whitespacesAndNewlines)
                self.recordAppleLatencyIfAvailable()
                if self.isContinuousSession {
                    // Stay hot! Roll over the recognition request cleanly without stopping AVAudioEngine.
                    self.baseDraft = ""
                    self.latestTranscript = ""
                    self.partialTranscript = ""
                    if !finalPrompt.isEmpty && !Self.isBackchannelFiller(finalPrompt) {
                        self.finalTranscript = finalPrompt
                    }
                    if let recognizer = self.speechRecognizer, recognizer.isAvailable {
                        self.startRecognitionTask(recognizer: recognizer)
                    }
                    if !finalPrompt.isEmpty && !Self.isBackchannelFiller(finalPrompt) {
                        onAutoSubmit(finalPrompt)
                    }
                } else {
                    if !finalPrompt.isEmpty {
                        self.finalTranscript = finalPrompt
                    }
                    self.stop(onStateChange: self.activeOnStateChange)
                    if !finalPrompt.isEmpty {
                        onAutoSubmit(finalPrompt)
                    }
                }
            }
        }
    }

    public func stop(onStateChange: ((Bool) -> Void)? = nil) {
        rolloverGeneration &+= 1
        submittedCurrentUtterance = false
        isPushToTalkActive = false
        isTranscribing = false
        speechStartClock = nil
        silenceTimer?.invalidate()
        silenceTimer = nil
        if let observer = configChangeObserver {
            NotificationCenter.default.removeObserver(observer)
            configChangeObserver = nil
        }
        isContinuousSession = false
        activeBox.setRequest(nil)
        activeBox.setPushToTalkHeld(false)
        activeBox.resetMetering()
        if audioEngine.isRunning {
            audioEngine.stop()
        }
        audioEngine.inputNode.removeTap(onBus: 0)
        recognitionRequest?.endAudio()
        recognitionRequest = nil
        recognitionTask?.cancel()
        recognitionTask = nil
        baseDraft = ""
        latestTranscript = ""
        partialTranscript = ""
        isSpeechDetected = false
        activeOnUpdate = nil
        activeOnAutoSubmit = nil
        let cb = onStateChange ?? activeOnStateChange
        activeOnStateChange = nil
        isListening = false
        audioLevel = 0
        cb?(false)
    }
}
