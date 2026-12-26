import Foundation
import FoundationModels

struct Request: Decodable {
    let instructions: String
    let prompt: String
}

func emit(_ object: [String: Any]) {
    if let data = try? JSONSerialization.data(withJSONObject: object), let line = String(data: data, encoding: .utf8) {
        print(line)
        fflush(stdout)
    }
}

let input = FileHandle.standardInput.readDataToEndOfFile()
guard let request = try? JSONDecoder().decode(Request.self, from: input) else {
    emit(["error": "Bad request"])
    exit(1)
}

switch SystemLanguageModel.default.availability {
case .available:
    break
case .unavailable(let reason):
    emit(["error": "Apple Intelligence isn't available on this Mac (\(reason))"])
    exit(0)
}

let session = LanguageModelSession(instructions: request.instructions)
var sent = ""
do {
    for try await snapshot in session.streamResponse(to: request.prompt) {
        let text = snapshot.content
        if text.hasPrefix(sent) {
            let delta = String(text.dropFirst(sent.count))
            if !delta.isEmpty { emit(["delta": delta]) }
        } else {
            emit(["replace": text])
        }
        sent = text
    }
    emit(["done": true])
} catch LanguageModelSession.GenerationError.exceededContextWindowSize {
    emit(["error": "This page is too long for the on-device model.", "tooLong": true])
} catch {
    emit(["error": error.localizedDescription])
}
