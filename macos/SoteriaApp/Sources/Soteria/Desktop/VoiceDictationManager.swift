import AVFoundation
import Foundation
import Speech

/// Native macOS push-to-talk & Wingman hands-free dictation using `AVAudioEngine` + `SFSpeechRecognizer`.
/// Zero external binaries; requests microphone and speech permission only when clicked.
@MainActor
public final class VoiceDictationManager: ObservableObject {
    @Published public private(set) var isListening: Bool = false
    @Published public private(set) var audioLevel: CGFloat = 0
    @Published public private(set) var errorMessage: String?

    private let audioEngine = AVAudioEngine()
    private var recognitionRequest: SFSpeechAudioBufferRecognitionRequest?
    private var recognitionTask: SFSpeechRecognitionTask?
    private let speechRecognizer = SFSpeechRecognizer()
    private var baseDraft: String = ""
    private var latestTranscript: String = ""
    private var silenceTimer: Timer?

    public init() {}

    public func toggle(
        currentDraft: String,
        silenceAutoSubmitSeconds: TimeInterval? = nil,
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
            onUpdate: onUpdate,
            onAutoSubmit: onAutoSubmit,
            onStateChange: onStateChange
        )
    }

    public func start(
        currentDraft: String,
        silenceAutoSubmitSeconds: TimeInterval? = nil,
        onUpdate: @escaping (String) -> Void,
        onAutoSubmit: ((String) -> Void)? = nil,
        onStateChange: ((Bool) -> Void)? = nil
    ) {
        errorMessage = nil
        baseDraft = currentDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        latestTranscript = baseDraft

        SFSpeechRecognizer.requestAuthorization { [weak self] authStatus in
            Task { @MainActor [weak self] in
                guard let self else { return }
                guard authStatus == .authorized else {
                    self.errorMessage = "Allow Speech Recognition in System Settings to use voice input."
                    onStateChange?(false)
                    return
                }
                AVCaptureDevice.requestAccess(for: .audio) { [weak self] micAllowed in
                    Task { @MainActor [weak self] in
                        guard let self else { return }
                        guard micAllowed else {
                            self.errorMessage = "Allow Microphone in System Settings to use voice input."
                            onStateChange?(false)
                            return
                        }
                        self.beginCapture(
                            silenceAutoSubmitSeconds: silenceAutoSubmitSeconds,
                            onUpdate: onUpdate,
                            onAutoSubmit: onAutoSubmit,
                            onStateChange: onStateChange
                        )
                    }
                }
            }
        }
    }

    private func beginCapture(
        silenceAutoSubmitSeconds: TimeInterval?,
        onUpdate: @escaping (String) -> Void,
        onAutoSubmit: ((String) -> Void)?,
        onStateChange: ((Bool) -> Void)?
    ) {
        stop(onStateChange: onStateChange)
        guard let recognizer = speechRecognizer, recognizer.isAvailable else {
            errorMessage = "Speech recognition is temporarily unavailable."
            onStateChange?(false)
            return
        }

        let request = SFSpeechAudioBufferRecognitionRequest()
        request.shouldReportPartialResults = true
        if recognizer.supportsOnDeviceRecognition {
            request.requiresOnDeviceRecognition = true
        }
        recognitionRequest = request

        let inputNode = audioEngine.inputNode
        let format = inputNode.outputFormat(forBus: 0)
        inputNode.removeTap(onBus: 0)
        inputNode.installTap(onBus: 0, bufferSize: 1024, format: format) { [weak self, weak request] buffer, _ in
            request?.append(buffer)
            let frameLen = Int(buffer.frameLength)
            if frameLen > 0, let channelData = buffer.floatChannelData?[0] {
                var sum: Float = 0
                let step = max(1, frameLen / 128)
                var count: Int = 0
                var idx = 0
                while idx < frameLen {
                    let s = channelData[idx]
                    sum += s * s
                    count += 1
                    idx += step
                }
                let rms = sqrt(sum / Float(max(1, count)))
                let normalized = CGFloat(min(1.0, max(0.0, rms * 14.0)))
                Task { @MainActor [weak self] in
                    guard let self, self.isListening else { return }
                    self.audioLevel = self.audioLevel * 0.55 + normalized * 0.45
                }
            }
        }

        do {
            audioEngine.prepare()
            try audioEngine.start()
            isListening = true
            onStateChange?(true)
        } catch {
            stop(onStateChange: onStateChange)
            errorMessage = "Microphone couldn't start. Check System Settings → Privacy & Security → Microphone."
            return
        }

        recognitionTask = recognizer.recognitionTask(with: request) { [weak self] result, error in
            Task { @MainActor [weak self] in
                guard let self else { return }
                if let result {
                    let spoken = result.bestTranscription.formattedString
                    let combined = self.baseDraft.isEmpty ? spoken : "\(self.baseDraft) \(spoken)"
                    self.latestTranscript = combined
                    onUpdate(combined)

                    if let silenceSeconds = silenceAutoSubmitSeconds,
                       let onAutoSubmit,
                       !spoken.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                        self.scheduleSilenceSubmit(
                            after: silenceSeconds,
                            onAutoSubmit: onAutoSubmit,
                            onStateChange: onStateChange
                        )
                    }
                }
                if error != nil || result?.isFinal == true {
                    self.stop(onStateChange: onStateChange)
                }
            }
        }
    }

    private func scheduleSilenceSubmit(
        after seconds: TimeInterval,
        onAutoSubmit: @escaping (String) -> Void,
        onStateChange: ((Bool) -> Void)?
    ) {
        silenceTimer?.invalidate()
        silenceTimer = Timer.scheduledTimer(withTimeInterval: seconds, repeats: false) { [weak self] _ in
            Task { @MainActor [weak self] in
                guard let self, self.isListening else { return }
                let finalPrompt = self.latestTranscript.trimmingCharacters(in: .whitespacesAndNewlines)
                self.stop(onStateChange: onStateChange)
                if !finalPrompt.isEmpty {
                    onAutoSubmit(finalPrompt)
                }
            }
        }
    }

    public func stop(onStateChange: ((Bool) -> Void)? = nil) {
        silenceTimer?.invalidate()
        silenceTimer = nil
        if audioEngine.isRunning {
            audioEngine.stop()
        }
        audioEngine.inputNode.removeTap(onBus: 0)
        recognitionRequest?.endAudio()
        recognitionRequest = nil
        recognitionTask?.cancel()
        recognitionTask = nil
        isListening = false
        audioLevel = 0
        onStateChange?(false)
    }
}
