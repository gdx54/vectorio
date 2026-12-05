import Foundation
import os

enum AppLocalization {
    struct Selection: Sendable {
        let bundle: Bundle
        let locale: Locale

        init(language: String?, resources: Bundle = .main) {
            if let language, let path = resources.path(forResource: language, ofType: "lproj"),
               let translations = Bundle(path: path) {
                bundle = translations
                locale = Locale(identifier: language == "es" ? "es_ES" : "en_US")
            } else {
                bundle = resources
                locale = .autoupdatingCurrent
            }
        }

        func text(_ key: String) -> String {
            bundle.localizedString(forKey: key, value: key, table: "Localizable")
        }
    }

    private static let state = OSAllocatedUnfairLock(initialState: Selection(language: nil))

    static func select(_ language: String?) {
        let selection = Selection(language: language)
        state.withLock { $0 = selection }
    }

    static var locale: Locale { state.withLock { $0.locale } }

    static func text(_ key: String) -> String {
        let selection = state.withLock { $0 }
        return selection.text(key)
    }
}

func L(_ key: String) -> String {
    AppLocalization.text(key)
}
