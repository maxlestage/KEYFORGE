/// Les réglages partagés avec l'app vibrent ; ici non : l'extension ne sait pas si l'utilisateur l'a coupé.
enum Haptics {
    static func tap() {}
    static func selection() {}
}
