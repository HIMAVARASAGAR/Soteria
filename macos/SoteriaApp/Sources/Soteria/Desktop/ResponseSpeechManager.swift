import AVFoundation
import Foundation

/// Native macOS speech synthesizer for reading assistant and Wingman responses aloud.
@MainActor
public final class ResponseSpeechManager: NSObject, ObservableObject {
    @Published public private(set) var speakingMessageID: String? = nil
    @Published public private(set) var isSpeaking: Bool = false
    @Published public private(set) var isDucking: Bool = false
    @Published public var isMuted: Bool = false {
        didSet {
            if isMuted {
                stopSpeaking()
            }
        }
    }
    @Published public var selectedVoiceIdentifier: String? = nil
    @Published public var speechRate: Float = AVSpeechUtteranceDefaultSpeechRate {
        didSet {
            let clamped = Self.clampSpeechRate(speechRate)
            if clamped != speechRate {
                speechRate = clamped
            }
        }
    }

    private let synthesizer = AVSpeechSynthesizer()

    public override init() {
        super.init()
        synthesizer.delegate = self
    }

    public func toggleSpeak(messageID: String, markdown: String) {
        if speakingMessageID == messageID {
            stopSpeaking()
            return
        }
        speak(text: markdown, messageID: messageID, interrupt: true)
    }

    public func speak(text: String, messageID: String = "wingman-reply", interrupt: Bool = true) {
        guard !isMuted else { return }
        let spoken = Self.plainSpokenText(from: text)
        guard !spoken.isEmpty else { return }

        if synthesizer.isSpeaking || synthesizer.isPaused {
            if interrupt {
                synthesizer.stopSpeaking(at: .immediate)
            } else {
                return
            }
        }
        let utterance = AVSpeechUtterance(string: spoken)
        utterance.rate = Self.clampSpeechRate(speechRate)
        utterance.volume = isDucking ? 0.22 : 1.0
        if let voiceID = selectedVoiceIdentifier,
           let voice = AVSpeechSynthesisVoice(identifier: voiceID)
        {
            utterance.voice = voice
        }
        speakingMessageID = messageID
        isSpeaking = true
        synthesizer.speak(utterance)
    }

    public func stop() {
        stopSpeaking()
    }

    public func stopSpeaking() {
        if synthesizer.isSpeaking || synthesizer.isPaused {
            synthesizer.stopSpeaking(at: .immediate)
        }
        speakingMessageID = nil
        isSpeaking = false
        isDucking = false
    }

    /// Immediate zero-latency stop when the user speaks over Wingman.
    public func bargeInStop() {
        stopSpeaking()
    }

    public func setMuted(_ muted: Bool) {
        isMuted = muted
    }

    /// Temporarily softens/pauses active speech during brief voice overlap.
    public func setDucking(_ ducked: Bool) {
        guard isDucking != ducked else { return }
        isDucking = ducked
        guard synthesizer.isSpeaking || synthesizer.isPaused else { return }
        if ducked {
            synthesizer.pauseSpeaking(at: .immediate)
        } else {
            synthesizer.continueSpeaking()
        }
    }

    /// Returns installed macOS synthesis voices, prioritizing current locale & higher quality.
    public func availableVoices() -> [AVSpeechSynthesisVoice] {
        let currentLang = Locale.current.language.languageCode?.identifier ?? "en"
        return AVSpeechSynthesisVoice.speechVoices().sorted { lhs, rhs in
            let lMatchesLocale = lhs.language.hasPrefix(currentLang)
            let rMatchesLocale = rhs.language.hasPrefix(currentLang)
            if lMatchesLocale != rMatchesLocale {
                return lMatchesLocale
            }
            if lhs.quality.rawValue != rhs.quality.rawValue {
                return lhs.quality.rawValue > rhs.quality.rawValue
            }
            return lhs.name.localizedCaseInsensitiveCompare(rhs.name) == .orderedAscending
        }
    }

    nonisolated public static func clampSpeechRate(_ rate: Float) -> Float {
        min(max(rate, AVSpeechUtteranceMinimumSpeechRate), AVSpeechUtteranceMaximumSpeechRate)
    }

    /// Strips Markdown formatting, fenced code blocks, and URL syntax into natural spoken prose.
    nonisolated public static func plainSpokenText(from markdown: String) -> String {
        var text = markdown
        // Replace fenced code blocks with a brief spoken cue instead of reading raw punctuation.
        if let fenceRegex = try? NSRegularExpression(pattern: #"```[\s\S]*?```"#, options: []) {
            text = fenceRegex.stringByReplacingMatches(
                in: text,
                range: NSRange(text.startIndex..., in: text),
                withTemplate: " "
            )
        }
        // Convert markdown links [label](url) -> label
        if let linkRegex = try? NSRegularExpression(pattern: #"\[([^\]]+)\]\([^\)]+\)"#, options: []) {
            text = linkRegex.stringByReplacingMatches(
                in: text,
                range: NSRange(text.startIndex..., in: text),
                withTemplate: "$1"
            )
        }
        // Strip heading markers, blockquotes, list bullets, bold/italic/code markers
        let replacements: [(String, String)] = [
            (#"(?m)^\s{0,3}#{1,6}\s+"#, ""),
            (#"(?m)^\s*>\s?"#, ""),
            (#"(?m)^\s*[-*+]\s+"#, ""),
            (#"`([^`]+)`"#, "$1"),
            (#"\*\*([^*]+)\*\*"#, "$1"),
            (#"__([^_]+)__"#, "$1"),
            (#"\*([^*]+)\*"#, "$1"),
        ]
        for (pattern, template) in replacements {
            if let regex = try? NSRegularExpression(pattern: pattern, options: []) {
                text = regex.stringByReplacingMatches(
                    in: text,
                    range: NSRange(text.startIndex..., in: text),
                    withTemplate: template
                )
            }
        }
        return text
            .replacingOccurrences(of: "\n", with: " ")
            .replacingOccurrences(of: #"\s+"#, with: " ", options: .regularExpression)
            .trimmingCharacters(in: .whitespacesAndNewlines)
    }
}

extension ResponseSpeechManager: AVSpeechSynthesizerDelegate {
    nonisolated public func speechSynthesizer(
        _ synthesizer: AVSpeechSynthesizer,
        didFinish utterance: AVSpeechUtterance
    ) {
        Task { @MainActor [weak self] in
            self?.speakingMessageID = nil
            self?.isSpeaking = false
            self?.isDucking = false
        }
    }

    nonisolated public func speechSynthesizer(
        _ synthesizer: AVSpeechSynthesizer,
        didCancel utterance: AVSpeechUtterance
    ) {
        Task { @MainActor [weak self] in
            self?.speakingMessageID = nil
            self?.isSpeaking = false
            self?.isDucking = false
        }
    }
}
