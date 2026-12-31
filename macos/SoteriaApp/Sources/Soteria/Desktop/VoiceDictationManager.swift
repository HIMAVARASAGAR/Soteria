import AVFoundation
import Foundation
import Speech

/// Thread-safe holder for the active recognition request and TTS echo-gating state so the
/// realtime `AVAudioEngine` tap can roll over utterances without ever tearing down audio capture.
private final class ActiveAudioCaptureBox: @unchecked Sendable {
    private let lock = NSLock()
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var speakingTTS: Bool = false
    private var lastPublishedLevel: CGFloat = 0
    private var lastPublishUptime: TimeInterval = 0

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

    func resetMetering() {
        lock.lock()
        lastPublishedLevel = 0
        lastPublishUptime = 0
        lock.unlock()
    }

    func appendIfAllowed(_ buffer: AVAudioPCMBuffer, rms: Float) {
        lock.lock()
        let req = request
        let tts = speakingTTS
        lock.unlock()
        guard let req else { return }
        if VoiceDictationManager.shouldGateVoiceEnergy(rms: rms, isSpeakingTTS: tts) {
            return
        }
        req.append(buffer)
    }

    /// Computes a smoothed meter level and returns it ONLY when changed noticeably (or decaying to 0)
    /// at <= ~30Hz, avoiding idle MainActor/SwiftUI redraws during silence.
    func nextLevelToPublish(rms: Float, now: TimeInterval) -> CGFloat? {
        let normalized = CGFloat(min(1.0, max(0.0, rms * 14.0)))
        lock.lock()
        let previous = lastPublishedLevel
        let smoothed = previous * 0.55 + normalized * 0.45
        let clamped = smoothed < 0.004 ? 0 : smoothed
        let elapsed = now - lastPublishUptime
        let shouldPublish = VoiceDictationManager.shouldDispatchAudioLevel(
            lastLevel: previous,
            newLevel: clamped,
            elapsed: elapsed
        )
        if shouldPublish {
            lastPublishedLevel = clamped
            lastPublishUptime = now
        }
        lock.unlock()
        return shouldPublish ? clamped : nil
    }
}

/// Native macOS push-to-talk & Wingman hands-free continuous dictation using `AVAudioEngine` +
/// on-device `SFSpeechRecognizer`. Zero external binaries, zero network tokens during silence.
@MainActor
public final class VoiceDictationManager: ObservableObject {
    @Published public private(set) var isListening: Bool = false
    @Published public private(set) var isContinuousSession: Bool = false
    @Published public private(set) var audioLevel: CGFloat = 0
    @Published public private(set) var errorMessage: String?

    private let audioEngine = AVAudioEngine()
    private let activeBox = ActiveAudioCaptureBox()
    private var recognitionRequest: SFSpeechAudioBufferRecognitionRequest?
    private var recognitionTask: SFSpeechRecognitionTask?
    private let speechRecognizer = SFSpeechRecognizer()
    private var baseDraft: String = ""
    private var latestTranscript: String = ""
    private var silenceTimer: Timer?
    private var rolloverGeneration: UInt64 = 0
    private var submittedCurrentUtterance: Bool = false
    private var configChangeObserver: NSObjectProtocol?

    private var activeSilenceSeconds: TimeInterval?
    private var activeOnUpdate: ((String) -> Void)?
    private var activeOnAutoSubmit: ((String) -> Void)?
    private var activeOnStateChange: ((Bool) -> Void)?

    public init() {}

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

    /// Detects short 1–2 word deterministic interrupt commands so they endpoint faster (~300ms).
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
    /// `defaultSeconds` (~420ms in continuous Wingman live mode).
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

        let micStatus = AVCaptureDevice.authorizationStatus(for: .audio)
        let speechStatus = SFSpeechRecognizer.authorizationStatus()

        switch Self.evaluatePermissions(micStatus: micStatus, speechStatus: speechStatus) {
        case .ready:
            beginCapture(
                silenceAutoSubmitSeconds: silenceAutoSubmitSeconds,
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
                        silenceAutoSubmitSeconds: silenceAutoSubmitSeconds,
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

    private func beginCapture(
        silenceAutoSubmitSeconds: TimeInterval?,
        continuous: Bool,
        onUpdate: @escaping (String) -> Void,
        onAutoSubmit: ((String) -> Void)?,
        onStateChange: ((Bool) -> Void)?
    ) {
        stop(onStateChange: nil)
        guard let recognizer = speechRecognizer, recognizer.isAvailable else {
            errorMessage = "Speech recognition is temporarily unavailable."
            onStateChange?(false)
            return
        }

        isContinuousSession = continuous
        activeSilenceSeconds = silenceAutoSubmitSeconds
        activeOnUpdate = onUpdate
        activeOnAutoSubmit = onAutoSubmit
        activeOnStateChange = onStateChange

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
                if self.isContinuousSession, let recognizer = self.speechRecognizer, recognizer.isAvailable {
                    self.rolloverContinuousRecognition()
                } else {
                    self.stop(onStateChange: self.activeOnStateChange)
                }
            }
        }

        startRecognitionTask(recognizer: recognizer)

        let box = activeBox
        inputNode.removeTap(onBus: 0)
        inputNode.installTap(onBus: 0, bufferSize: 1024, format: format) { [weak self] buffer, _ in
            let frameLen = Int(buffer.frameLength)
            var rms: Float = 0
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
                rms = sqrt(sum / Float(max(1, count)))
            }
            box.appendIfAllowed(buffer, rms: rms)

            let now = ProcessInfo.processInfo.systemUptime
            if let nextLevel = box.nextLevelToPublish(rms: rms, now: now) {
                Task { @MainActor [weak self] in
                    guard let self, self.isListening else { return }
                    self.audioLevel = nextLevel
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

    /// Creates a fresh on-device `SFSpeechAudioBufferRecognitionRequest` + task while keeping
    /// `AVAudioEngine` running continuously (zero mic teardown between utterances).
    private func startRecognitionTask(recognizer: SFSpeechRecognizer) {
        rolloverGeneration &+= 1
        let generation = rolloverGeneration
        submittedCurrentUtterance = false

        recognitionRequest?.endAudio()
        recognitionTask?.cancel()
        recognitionTask = nil

        let request = SFSpeechAudioBufferRecognitionRequest()
        request.shouldReportPartialResults = true
        if recognizer.supportsOnDeviceRecognition {
            request.requiresOnDeviceRecognition = true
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
                    self.activeOnUpdate?(combined)

                    let trimmedSpoken = spoken.trimmingCharacters(in: .whitespacesAndNewlines)
                    if let silenceSeconds = self.activeSilenceSeconds,
                       let onAutoSubmit = self.activeOnAutoSubmit,
                       !trimmedSpoken.isEmpty,
                       !self.submittedCurrentUtterance {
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

    private func rolloverContinuousRecognition() {
        silenceTimer?.invalidate()
        silenceTimer = nil
        baseDraft = ""
        latestTranscript = ""
        guard isContinuousSession, isListening, let recognizer = speechRecognizer, recognizer.isAvailable else {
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
                self.submittedCurrentUtterance = true
                let finalPrompt = self.latestTranscript.trimmingCharacters(in: .whitespacesAndNewlines)
                if self.isContinuousSession {
                    // Stay hot! Roll over the recognition request cleanly without stopping AVAudioEngine.
                    self.baseDraft = ""
                    self.latestTranscript = ""
                    if let recognizer = self.speechRecognizer, recognizer.isAvailable {
                        self.startRecognitionTask(recognizer: recognizer)
                    }
                    if !finalPrompt.isEmpty && !Self.isBackchannelFiller(finalPrompt) {
                        onAutoSubmit(finalPrompt)
                    }
                } else {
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
        silenceTimer?.invalidate()
        silenceTimer = nil
        if let observer = configChangeObserver {
            NotificationCenter.default.removeObserver(observer)
            configChangeObserver = nil
        }
        isContinuousSession = false
        activeBox.setRequest(nil)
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
        activeOnUpdate = nil
        activeOnAutoSubmit = nil
        let cb = onStateChange ?? activeOnStateChange
        activeOnStateChange = nil
        isListening = false
        audioLevel = 0
        cb?(false)
    }
}
