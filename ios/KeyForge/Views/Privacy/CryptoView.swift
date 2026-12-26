import SwiftUI

/// Les protections : ce qui protège quoi, où sont les clés, et l'entretien du coffre (relecture complète,
/// compactage, renouvellement des clés). Les explications se lisent coffre fermé.
struct CryptoView: View {
    let open: (ControlRoute) -> Void
    @Environment(VaultStore.self) private var vault
    @Environment(AppSettings.self) private var settings
    @State private var care = VaultCare()
    @State private var isRenewing = false

    private var isInterrupted: Bool { vault.status?.state == .closed(.renewal) }

    var body: some View {
        ControlPage {
            keys
            if let work = care.work {
                WorkingView(title: work.title, message: work.message).forgeCard()
            } else {
                if let outcome = care.outcome { OutcomeCard(outcome: outcome, open: open) }
                maintenance
            }
        } side: {
            guide
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(ForgeBackground(intensity: 0.5))
        .navigationTitle("Protections")
        .navigationBarTitleDisplayMode(.inline)
        .animation(.snappy, value: care.work)
        .task(id: vault.version) { await care.loadDates(vault) }
        .onChange(of: vault.showsContent) { _, isShown in
            if !isShown { care.forgetContent() }
        }
        .confirmationDialog("Renouveler les clés\u{202F}?", isPresented: $isRenewing, titleVisibility: .visible) {
            Button("Clés maîtresses seulement") { renew(resealing: false) }
            Button("Toutes les clés, et tout chiffrer de nouveau") { renew(resealing: true) }
        } message: {
            Text("Par précaution, les clés maîtresses suffisent\u{A0}: c'est l'affaire d'un instant. Si une clé ou le coffre lui-même a pu être copié, renouvelez-les toutes\u{A0}: c'est plus long, et ce qui a été copié n'ouvrira pas la suite. Vos entrées, vos sauvegardes et vos autres appareils ne changent pas.")
        }
    }

    // MARK: Clés

    private var keys: some View {
        let protection = vault.status?.protection ?? .none
        return ForgeSection(title: "Clés du coffre", symbol: "key.fill") {
            ControlLabel(
                title: protection.title,
                detail: protection.explanation(isLockOn: settings.biometricLock, problem: vault.protectionProblem),
                symbol: protection == .secureEnclave ? "cpu.fill" : protection == .keychain ? "key.fill" : "key.slash.fill",
                color: protection == .secureEnclave ? .success : .gold
            )
            .accessibilityElement(children: .combine)
            if protection == .keychain {
                Button { open(.privacy) } label: { Text("Ouvrir Confidentialité").wideLabel() }
                    .buttonStyle(.bordered)
                    .tint(.ember)
            }
            if let dates = care.dates {
                ControlDivider()
                fact("Clés maîtresses posées", dates.master.relativeDay())
                fact("Clés des données posées", dates.data.relativeDay())
            }
        }
        .entrance()
    }

    private func fact(_ name: String, _ value: String) -> some View {
        LeadingRow {
            Text(name).foregroundStyle(Color.textSecondary).frame(maxWidth: .infinity, alignment: .leading)
            Text(value).foregroundStyle(Color.textPrimary)
        }
        .font(.footnote)
        .accessibilityElement(children: .combine)
    }

    // MARK: Entretien

    @ViewBuilder
    private var maintenance: some View {
        if vault.showsContent {
            task(
                "Vérifier tout le coffre", "checkmark.shield.fill",
                "Relit chaque enregistrement depuis le disque, puis chaque fichier joint, et contrôle que rien n'a été altéré, retiré ou remplacé. À faire de temps en temps, ou après un incident.",
                button: "Lancer la vérification"
            ) { await care.check(vault) }
            task(
                "Compacter le coffre", "arrow.down.right.and.arrow.up.left",
                "Rend à l'appareil la place laissée par ce qui a été effacé ou chiffré de nouveau. Rien d'autre ne change.",
                button: "Compacter"
            ) { await care.compact(vault) }
            ForgeSection(title: "Renouveler les clés", symbol: "arrow.triangle.2.circlepath") {
                Text("Remplace les clés par des neuves, tirées au sort. Les nouvelles sont rangées et relues avant que les anciennes ne soient oubliées\u{A0}: coupé en plein milieu, KeyForge retrouve à l'ouverture suivante celles qui ouvrent le coffre.")
                    .font(.footnote)
                    .foregroundStyle(Color.textSecondary)
                Button { isRenewing = true } label: { Text("Choisir le renouvellement").wideLabel() }
                    .buttonStyle(.bordered)
                    .tint(.ember)
            }
            .entrance(delay: 0.1)
        } else if isInterrupted {
            ForgeSection(title: "Renouvellement interrompu", symbol: "exclamationmark.triangle.fill") {
                Text("Les clés étaient en train de changer quand KeyForge s'est arrêté. Rien n'est perdu\u{A0}: les deux séries sont encore là. Ouvrir le coffre reconnaît la bonne et termine.")
                    .font(.footnote)
                    .foregroundStyle(Color.textSecondary)
                UnlockButton(title: "Terminer") { Task { await care.resume(vault) } }
                    .disabled(vault.phase != .closed)
            }
        } else if vault.status?.state.isPlainlyClosed == true {
            ForgeSection(title: "Entretien du coffre", symbol: "wrench.and.screwdriver.fill") {
                Text("Vérifier, compacter ou renouveler les clés demande d'ouvrir le coffre.")
                    .font(.footnote)
                    .foregroundStyle(Color.textSecondary)
                UnlockButton(title: "Ouvrir le coffre") { Task { await vault.unlock() } }
                    .disabled(vault.phase != .closed)
            }
        }
    }

    private func task(
        _ title: String, _ symbol: String, _ text: String, button: String, _ action: @escaping @MainActor () async -> Void
    ) -> some View {
        ForgeSection(title: title, symbol: symbol) {
            Text(text).font(.footnote).foregroundStyle(Color.textSecondary)
            Button {
                Haptics.tap()
                Task { await action() }
            } label: {
                Text(button).wideLabel()
            }
            .buttonStyle(.bordered)
            .tint(.ember)
        }
        .entrance(delay: 0.05)
    }

    private func renew(resealing: Bool) {
        Haptics.tap(.medium)
        Task {
            await care.renew(vault, resealing: resealing)
            if case .renewed = care.outcome { Haptics.success() }
        }
    }

    // MARK: Ce qui protège quoi

    private var guide: some View {
        VStack(spacing: 18) {
            ForgeSection(title: "Ce qui protège quoi", symbol: "lock.shield.fill") {
                ForEach(Array(Protection.all.enumerated()), id: \.element.id) { index, protection in
                    if index > 0 { ControlDivider() }
                    ProtectionRow(protection: protection)
                }
            }
            ForgeSection(title: "Ce que le chiffrement ne fait pas", symbol: "exclamationmark.shield.fill") {
                ForEach(Protection.limits, id: \.self) { limit in
                    Text(limit)
                        .font(.footnote)
                        .foregroundStyle(Color.textSecondary)
                        .frame(maxWidth: .infinity, alignment: .leading)
                }
            }
        }
    }
}

/// Une protection : la phrase simple d'abord, les algorithmes à la demande.
private struct ProtectionRow: View {
    let protection: Protection
    @State private var isExpanded = false

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ControlLabel(title: protection.title, detail: protection.plain, symbol: protection.symbol)
                .accessibilityElement(children: .combine)
            Button {
                withAnimation(.snappy) { isExpanded.toggle() }
            } label: {
                Label(isExpanded ? "Masquer les algorithmes" : "Voir les algorithmes", systemImage: "function")
                    .font(.footnote.weight(.semibold))
                    .frame(minHeight: 44)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .foregroundStyle(Color.gold)
            .accessibilityLabel("Algorithmes\u{A0}: \(protection.title)")
            .accessibilityValue(isExpanded ? "Affichés" : "Masqués")
            if isExpanded {
                Text(protection.algorithms)
                    .font(.system(.footnote, design: .monospaced))
                    .foregroundStyle(Color.textPrimary)
                    .textSelection(.enabled)
                    .padding(12)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(RoundedRectangle(cornerRadius: 14, style: .continuous).fill(Color.well))
            }
        }
    }
}

/// Ce qu'un travail a donné.
private struct OutcomeCard: View {
    let outcome: VaultCare.Outcome
    let open: (ControlRoute) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            switch outcome {
            case .checked(let check): checked(check)
            case .compacted(let hasShrunk):
                line(
                    hasShrunk ? "Coffre compacté" : "Rien à compacter",
                    hasShrunk ? "La place libérée est rendue à l'appareil." : "Le coffre n'occupait pas de place en trop."
                )
            case .renewed(let resealed):
                line("Clés renouvelées", resealed
                    ? "Clés maîtresses et clés des données sont neuves, et chaque enregistrement a été chiffré de nouveau."
                    : "Les clés maîtresses sont neuves, et les anciennes n'ouvrent plus ce coffre. Si l'une d'elles a pu être copiée, renouvelez aussi toutes les clés\u{A0}: celles des données, elles, n'ont pas changé.")
            case .resumed:
                line("Renouvellement terminé", "Le coffre s'est ouvert, et une seule série de clés reste en service.")
            case .failed(let work, let message, let isDamaged):
                line("\(work.title)\u{A0}: échec", message, isGood: false)
                if work == .resealing {
                    note("Les clés maîtresses, elles, sont déjà renouvelées. Le coffre reste entier sous les anciennes clés de données.")
                }
                if isDamaged {
                    note("Rien n'a été effacé. Si la vérification échoue encore après avoir rouvert KeyForge, restaurez une sauvegarde.")
                    action("Restaurer une sauvegarde", .restore)
                }
            }
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .forgeCard()
        .entrance()
    }

    @ViewBuilder
    private func checked(_ check: VaultCare.Check) -> some View {
        line(
            check.isSound ? "Le coffre est intact" : "Des fichiers joints sont endommagés",
            "\(counted(check.report.records, "enregistrement relu et authentifié", "enregistrements relus et authentifiés")), à la version \(check.report.generation.formatted()) du coffre.",
            isGood: check.isSound
        )
        if !check.report.fileIntact {
            note("Le fichier portait un défaut mineur, que la relecture a réparé. Aucune donnée n'est touchée.")
        }
        if !check.damaged.isEmpty {
            ForEach(check.damaged) { file in
                let item = file.items.first
                ControlDivider()
                ControlRow(
                    title: item.map { $0.title.isEmpty ? "Sans titre" : $0.title } ?? "Fichier d'une version passée",
                    detail: file.isMissing ? "Son fichier a disparu." : "Son fichier est altéré.",
                    symbol: "doc.fill", color: .danger, action: item.map { item in { open(.item(item.id)) } }
                )
            }
            note("Une sauvegarde faite avant l'incident contient peut-être encore ces fichiers.")
            action("Restaurer une sauvegarde", .restore)
        }
    }

    private func line(_ title: String, _ detail: String, isGood: Bool = true) -> some View {
        ControlLabel(
            title: title, detail: detail, symbol: isGood ? "checkmark.seal.fill" : "exclamationmark.octagon.fill",
            color: isGood ? .success : .danger
        )
        .accessibilityElement(children: .combine)
    }

    private func note(_ text: String) -> some View {
        Text(text).font(.footnote).foregroundStyle(Color.textSecondary)
    }

    private func action(_ title: String, _ route: ControlRoute) -> some View {
        Button { open(route) } label: { Text(title).wideLabel() }.buttonStyle(.bordered).tint(.ember)
    }
}
