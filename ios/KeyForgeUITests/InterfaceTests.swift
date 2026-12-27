import XCTest

/// Quelques parcours dans la vraie app, touchés comme par quelqu'un : du premier lancement à un secret
/// retrouvé. Ce que font les écrans est testé ailleurs (KeyForgeTests) ; ici, qu'un toucher y mène.
///
/// Chaque test a son coffre, vide (`InterfaceTest`, dans KeyForgeApp.swift). Un élément se cherche par ce
/// que VoiceOver en dit : renommé dans une vue, il se renomme ici. La sauvegarde et la restauration, qui
/// passent par le sélecteur de fichiers d'iOS, n'y sont pas.
@MainActor
final class InterfaceTests: XCTestCase {
    private lazy var app = XCUIApplication()

    /// Large : un simulateur partagé met parfois une minute à lancer l'app.
    private static let patience: TimeInterval = 90

    // MARK: Parcours

    /// La présentation, le coffre créé, un identifiant ajouté, son mot de passe retrouvé.
    func testFirstLaunch() {
        launch()
        XCTAssertTrue(button("Continuer").waitForExistence(timeout: Self.patience), "La présentation ne s'ouvre pas")
        for _ in 0..<6 where !button("Commencer").exists {
            if button("Continuer").exists { button("Continuer").tap() }
            _ = button("Commencer").waitForExistence(timeout: 3)
        }
        tap(button("Commencer"), until: text("Votre coffre"))
        tap(button("Commencer"), until: text("Votre coffre est prêt"))
        let password = addLogin("Essai1", from: addButton)
        reveal(password)
    }

    /// Verrouillé, le coffre ne montre plus rien ; rouvert, puis relancé, il a tout gardé.
    func testLockAndReopen() {
        let vault = launch()
        createVault()
        let password = addLogin("Essai1", from: addButton)

        tap(tab("Accueil"), until: lockButton)
        tap(lockButton, until: text("Coffre verrouillé"))
        // Le temps que l'écran d'avant s'efface.
        let gone = XCTNSPredicateExpectation(predicate: NSPredicate(format: "exists == false"), object: element("Essai1"))
        XCTAssertEqual(XCTWaiter().wait(for: [gone], timeout: 5), .completed, "Un titre se lit coffre verrouillé")
        tap(button("Ouvrir le coffre"), until: lockButton)
        tap(tab("Coffre"), until: element("Essai1"))
        tap(element("Essai1"), until: button("Afficher\u{A0}: Mot de passe"))
        reveal(password)

        app.terminate()
        launch(vault)
        XCTAssertTrue(tab("Coffre").waitForExistence(timeout: Self.patience), "L'app ne se relance pas")
        tap(tab("Coffre"), until: element("Essai1"))
        tap(element("Essai1"), until: button("Afficher\u{A0}: Mot de passe"))
        reveal(password)
    }

    /// Un mot de passe forgé dans le générateur se range, et se retrouve tel quel.
    func testForgeAndStore() {
        launch()
        createVault()
        tap(tab("Générer"), until: button("Générer une nouvelle clé"))
        button("Générer une nouvelle clé").tap()
        let password = addLogin("Forge2", from: button("Enregistrer"))
        reveal(password)
    }

    /// Chaque onglet, chaque outil et une fiche, relus par l'audit d'accessibilité d'Apple.
    func testEveryPageIsAccessible() throws {
        executionTimeAllowance = 1200
        launch()
        createVault()
        _ = addLogin("Essai1", from: addButton)
        // Une page en défaut ne cache pas les suivantes.
        continueAfterFailure = true
        try audit("Fiche")
        tap(back, until: app.navigationBars["Coffre"])
        try audit("Coffre")
        for page in ["Accueil", "Réglages", "Outils"] {
            tap(tab(page), until: app.navigationBars[page])
            try audit(page)
        }
        for tool in ["Identités", "Partage", "Développeur", "Récupération", "Journal"] {
            tap(button(tool), until: app.navigationBars[tool])
            try audit(tool)
            tap(back, until: app.navigationBars["Outils"])
        }
        tap(tab("Générer"), until: button("Générer une nouvelle clé"))
        try audit("Générer")
    }

    // MARK: Étapes

    /// Lance l'app sur le coffre de ce nom, neuf par défaut.
    @discardableResult
    private func launch(_ vault: String = UUID().uuidString) -> String {
        continueAfterFailure = false
        app.launchArguments = ["-KeyForgeEssaiInterface", vault]
        app.launch()
        return vault
    }

    private func createVault() {
        XCTAssertTrue(button("Passer").waitForExistence(timeout: Self.patience), "La présentation ne s'ouvre pas")
        tap(button("Passer"), until: text("Votre coffre"))
        tap(button("Commencer"), until: text("Votre coffre est prêt"))
    }

    /// Ouvre l'éditeur, saisit un titre et un nom, enregistre. Rend le mot de passe que l'éditeur propose ;
    /// la fiche est alors affichée.
    private func addLogin(_ title: String, from opener: XCUIElement) -> String {
        let field = app.textFields["Titre (ex. Banque)"].firstMatch
        tap(opener, until: field)
        // Lu avant de taper : ensuite, le clavier peut le cacher.
        let password = app.textFields["Mot de passe"].firstMatch
        XCTAssertTrue(password.waitForExistence(timeout: 20), "Le mot de passe forgé ne se voit pas")
        let value = password.value as? String ?? ""
        // Vide, un champ donne son indication.
        XCTAssertGreaterThan(value.count, 12, "Aucun mot de passe forgé")
        type(title, in: field)
        type("ada@example.com", in: app.textFields["Identifiant ou e-mail"].firstMatch)
        tap(app.navigationBars.buttons["Enregistrer"].firstMatch, until: button("Afficher\u{A0}: Mot de passe"))
        return value
    }

    /// Masqué d'abord, montré à la demande, et le bon.
    private func reveal(_ password: String) {
        XCTAssertFalse(text(password).exists || secret(password).exists, "Le mot de passe se lit avant d'être demandé")
        tap(button("Afficher\u{A0}: Mot de passe"), until: button("Masquer\u{A0}: Mot de passe"))
        XCTAssertTrue(secret(password).waitForExistence(timeout: 10), "Le mot de passe affiché n'est pas celui enregistré")
    }

    /// Ce qui ne s'entend pas, ou s'annonce pour autre chose, est un échec. Le reste s'écrit dans le journal :
    /// l'audit mesure une zone sensible à la taille du dessin (`tapTarget` l'agrandit), et un contraste sur
    /// un fond animé. ThemeContrastTests et les captures en répondent.
    private func audit(_ page: String) throws {
        try app.performAccessibilityAudit(for: [.sufficientElementDescription, .trait]) { issue in
            print("Audit : \(page) : \(issue.compactDescription) : \(issue.element.map { "\($0)" } ?? "?")")
            return false
        }
        try app.performAccessibilityAudit(for: [.contrast, .dynamicType, .hitRegion, .textClipped]) { issue in
            print("Audit : \(page) (à voir) : \(issue.compactDescription) : \(issue.element.map { "\($0)" } ?? "?")")
            return true
        }
    }

    // MARK: Éléments

    /// Par le début de son nom : iOS y ajoute parfois celui d'un symbole, ou le détail d'une carte.
    private func button(_ name: String) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", name)).firstMatch
    }

    private func text(_ label: String) -> XCUIElement {
        app.staticTexts.matching(NSPredicate(format: "label == %@", label)).firstMatch
    }

    /// Un secret montré : son nom est l'étiquette, lui la valeur.
    private func secret(_ value: String) -> XCUIElement {
        app.staticTexts.matching(NSPredicate(format: "value == %@", value)).firstMatch
    }

    private func element(_ name: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", name)).firstMatch
    }

    // Le menu des raccourcis clavier tient à des boutons invisibles, du même nom que ceux-ci (Shortcuts.swift) :
    // cherchés partout, ce sont eux qui répondent.
    private var addButton: XCUIElement {
        app.scrollViews.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Ajouter un identifiant")).firstMatch
    }

    private var lockButton: XCUIElement { app.navigationBars.buttons["Verrouiller le coffre"].firstMatch }

    private func tab(_ name: String) -> XCUIElement { app.tabBars.buttons[name].firstMatch }

    /// Le nom qu'iOS lui donne, quand il en donne un ; sinon le premier bouton de la barre.
    private var back: XCUIElement {
        let named = app.navigationBars.buttons["BackButton"].firstMatch
        return named.exists ? named : app.navigationBars.buttons.firstMatch
    }

    // MARK: Gestes

    /// Touche `element` jusqu'à ce que `result` paraisse : un toucher peut se perdre pendant une transition.
    /// `element` disparu n'est pas touché de nouveau : rien ne se fait deux fois.
    private func tap(
        _ element: XCUIElement, until result: XCUIElement, file: StaticString = #filePath, line: UInt = #line
    ) {
        for attempt in 0..<3 {
            if element.waitForExistence(timeout: attempt == 0 ? 20 : 2) {
                // Une page qui arrive en fondu ne se touche pas encore.
                if !isTouchable(element, within: 5) {
                    // Sous la barre d'onglets, ou défilé trop loin.
                    if attempt == 1 { app.swipeDown(velocity: .slow) } else { app.swipeUp(velocity: .slow) }
                }
                if isTouchable(element, within: 3) { element.tap() }
            }
            if result.waitForExistence(timeout: 15) { return }
        }
        let area = (try? element.snapshot().frame).map { "\($0)" } ?? "disparu"
        XCTFail("Après un toucher sur \(element) (\(area)), pas de \(result)", file: file, line: line)
    }

    /// `isHittable` fait échouer le test sur un élément sans place à l'écran, pendant une transition : elle se
    /// lit d'abord, d'une façon qui n'échoue pas.
    private func isTouchable(_ element: XCUIElement, within delay: TimeInterval) -> Bool {
        let end = Date(timeIntervalSinceNow: delay)
        repeat {
            if let frame = try? element.snapshot().frame, !frame.isEmpty, app.frame.contains(CGPoint(x: frame.midX, y: frame.midY)),
               element.isHittable { return true }
            RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.3))
        } while Date() < end
        return false
    }

    private func type(_ value: String, in field: XCUIElement, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertTrue(field.waitForExistence(timeout: 10), "Champ introuvable : \(field)", file: file, line: line)
        field.tap()
        field.typeText(value)
    }
}
