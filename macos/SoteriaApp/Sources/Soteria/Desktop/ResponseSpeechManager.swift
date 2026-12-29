import AVFoundation
import Foundation

/// Native macOS speech synthesizer for reading assistant responses aloud.
@MainActor
public final class ResponseSpeechManager: NSObject, ObservableObject {
    @Published public private(set) var speakingMessageID: String? = nil

    private let synthesizer = AVSpeechSynthesizer()

    public override init() {
        super.init()
        synthesizer.delegate = self
    }

    public func toggleSpeak(messageID: String, markdown: String) {
        if speakingMessageID == messageID {
            stop()
            return
        }
        let spoken = Self.plainSpokenText(from: markdown)
        guard !spoken.isEmpty else { return }

        if synthesizer.isSpeaking {
            synthesizer.stopSpeaking(at: .immediate)
        }
        let utterance = AVSpeechUtterance(string: spoken)
        utterance.rate = AVSpeechUtteranceDefaultSpeechRate
        speakingMessageID = messageID
        synthesizer.speak(utterance)
    }

    public func stop() {
        if synthesizer.isSpeaking || synthesizer.isPaused {
            synthesizer.stopSpeaking(at: .immediate)
        }
        speakingMessageID = nil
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
        }
    }

    nonisolated public func speechSynthesizer(
        _ synthesizer: AVSpeechSynthesizer,
        didCancel utterance: AVSpeechUtterance
    ) {
        Task { @MainActor [weak self] in
            self?.speakingMessageID = nil
        }
    }
}
