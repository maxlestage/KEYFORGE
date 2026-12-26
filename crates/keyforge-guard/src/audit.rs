use crate::site::{SiteSet, is_insecure};
use crate::{Finding, FindingKind, LeakStatus, Report, Severity, Subject, passwords, score, secrets};
use keyforge_domain::{
    BackupMode, BackupRecord, Contact, ContactStatus, Identity, IdentityStatus, Item, Millis, Payload,
};
use std::cmp::Reverse;
use std::collections::HashSet;

/// Au-delà, un mot de passe est signalé comme ancien.
pub const PASSWORD_MAX_AGE_DAYS: u64 = 365;
/// Une échéance plus proche est annoncée.
pub const EXPIRING_WITHIN_DAYS: u64 = 30;
/// Au-delà, une sauvegarde est ancienne.
pub const BACKUP_MAX_AGE_DAYS: u64 = 30;

/// Des codes de secours sont presque épuisés quand il en reste ce nombre, ou moins.
pub const RECOVERY_CODES_LOW: usize = 2;

/// Une clé publique ou un certificat, là où il est rangé.
#[derive(Clone, Copy, Debug)]
pub enum KeyHolder<'a> {
    /// Une entrée, clé SSH ou certificat.
    Item(&'a Item),
    /// Une identité.
    Identity(&'a Identity),
}

/// Ce qu'on reproche à une clé ou à un certificat, en plus de ses dates.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KeyFlaw {
    /// Son algorithme, sa taille ou sa signature ne protège plus.
    Weak,
    /// Sa validité n'a pas commencé.
    NotYetValid,
}

/// Examine un coffre ouvert. Ne lit et n'écrit rien d'autre que ses arguments.
///
/// `strength` mesure un mot de passe en bits : l'appelant donne celle du générateur, pour que
/// l'audit et l'écran d'analyse disent toujours la même chose. `flaws` juge de même les clés et les
/// certificats, que cette crate ne sait pas lire : rien à dire d'une clé illisible. Les entrées archivées
/// ou dans la corbeille ne comptent pas, sauf qu'une entrée archivée doit elle aussi être sauvegardée.
pub fn audit(
    items: &[Item],
    identities: &[Identity],
    contacts: &[Contact],
    backups: &[BackupRecord],
    now: Millis,
    strength: impl Fn(&str) -> f64,
    flaws: impl Fn(KeyHolder<'_>) -> Vec<KeyFlaw>,
) -> Report {
    let active: Vec<&Item> = items.iter().filter(|item| item.is_active()).collect();
    let mut findings = Vec::new();

    passwords::weak(&active, &strength, &mut findings);
    passwords::reused(&active, &mut findings);
    passwords::similar(&active, &mut findings);
    secrets::weak(&active, &strength, &mut findings);
    secrets::shared(&active, &mut findings);
    old_passwords(&active, now, &mut findings);
    item_expiries(&active, now, &mut findings);
    insecure_sites(&active, &mut findings);
    second_factors(&active, &mut findings);
    recovery_codes(&active, &mut findings);
    identity_expiries(identities, now, &mut findings);
    key_flaws(&active, identities, flaws, &mut findings);
    unverified_contacts(contacts, &mut findings);
    backup_state(items, identities, contacts, backups, now, &mut findings);

    // Le tri final ne dépend que des identifiants : l'ordre des groupes réutilisés ne doit
    // pas trahir l'ordre alphabétique des mots de passe.
    findings.sort_by(|a, b| {
        (Reverse(a.severity), a.kind, &a.subjects).cmp(&(Reverse(b.severity), b.kind, &b.subjects))
    });
    let is_empty = active.is_empty() && !identities.iter().any(|i| i.status == IdentityStatus::Active);
    Report {
        score: (!is_empty).then(|| score::score(&findings)),
        findings,
        leaks: LeakStatus::NotCheckableOffline,
        items: active.len(),
        passwords: active.iter().filter(|item| passwords::password(item).is_some()).count(),
    }
}

fn one(kind: FindingKind, severity: Severity, subject: Subject) -> Finding {
    Finding { kind, severity, subjects: vec![subject] }
}

fn older_than(date: Millis, days: u64, now: Millis) -> bool {
    now.since(date) > days * Millis::DAY
}

fn old_passwords(items: &[&Item], now: Millis, out: &mut Vec<Finding>) {
    for item in items {
        let Payload::Login(login) = &item.payload else { continue };
        let changed = login.password_changed_at.unwrap_or(item.created_at);
        if !login.password.is_empty() && older_than(changed, PASSWORD_MAX_AGE_DAYS, now) {
            out.push(one(FindingKind::OldPassword, Severity::Low, Subject::Item(item.id)));
        }
    }
}

/// L'échéance propre au contenu d'une entrée, et le constat quand elle est passée.
pub(crate) fn own_deadline(item: &Item) -> (Option<Millis>, FindingKind, Severity) {
    match &item.payload {
        Payload::Certificate(c) => (c.not_after, FindingKind::CertificateExpired, Severity::High),
        Payload::Payment(p) => (p.expiry(), FindingKind::Expired, Severity::Medium),
        Payload::ApiSecret(a) => {
            // Une période nulle (données venues d'ailleurs) serait échue pour toujours,
            // même juste après un renouvellement : elle ne prévoit rien.
            let days = a.rotate_every_days.filter(|days| *days > 0);
            let last = a.rotated_at.unwrap_or(item.created_at);
            (days.map(|d| last.plus_days(d.into())), FindingKind::RotationDue, Severity::Medium)
        }
        _ => (None, FindingKind::Expired, Severity::Medium),
    }
}

/// La dernière sauvegarde qui rendrait tout le coffre. Une partielle ne compte pas.
pub(crate) fn last_complete(backups: &[BackupRecord]) -> Option<&BackupRecord> {
    let complete = backups.iter().filter(|backup| backup.mode != BackupMode::Selective);
    complete.max_by_key(|backup| backup.created_at)
}

fn item_expiries(items: &[&Item], now: Millis, out: &mut Vec<Finding>) {
    let soon = now.plus_days(EXPIRING_WITHIN_DAYS);
    for item in items {
        let by = |date: Option<Millis>, limit: Millis| date.is_some_and(|date| date <= limit);
        let past = |date| by(date, now);
        let (due, kind, severity) = own_deadline(item);
        let own = past(due).then_some((kind, severity));
        // L'échéance choisie par l'utilisateur s'ajoute à celle du contenu, sans la répéter.
        let chosen = past(item.expires_at).then_some((FindingKind::Expired, Severity::Medium));
        let chosen = chosen.filter(|chosen| own != Some(*chosen));
        for (kind, severity) in own.into_iter().chain(chosen) {
            out.push(one(kind, severity, Subject::Item(item.id)));
        }
        if own.is_none() && chosen.is_none() && (by(due, soon) || by(item.expires_at, soon)) {
            out.push(one(FindingKind::ExpiringSoon, Severity::Low, Subject::Item(item.id)));
        }
    }
}

fn insecure_sites(items: &[&Item], out: &mut Vec<Finding>) {
    for item in items {
        let Payload::Login(login) = &item.payload else { continue };
        if login.urls.iter().any(|url| is_insecure(url)) {
            out.push(one(FindingKind::InsecureSite, Severity::Medium, Subject::Item(item.id)));
        }
    }
}

/// Les comptes en ligne sans code de validation. Un simple conseil : hors ligne, rien ne dit
/// si le site propose un second facteur, ni si l'utilisateur ne l'a pas ailleurs.
fn second_factors(items: &[&Item], out: &mut Vec<Finding>) {
    let mut passkeys = SiteSet::default();
    let mut codes = HashSet::new();
    for item in items {
        match &item.payload {
            Payload::Passkey(passkey) => passkeys.insert(&passkey.relying_party),
            // Un générateur rangé à part se reconnaît à son titre.
            Payload::Otp(_) => {
                codes.insert(item.title.trim().to_lowercase());
            }
            _ => {}
        }
    }
    let subjects: Vec<Subject> = items
        .iter()
        .filter(|item| {
            let Payload::Login(login) = &item.payload else { return false };
            !login.password.is_empty()
                && !login.urls.is_empty()
                && login.otp.as_ref().is_none_or(|otp| otp.is_empty())
                && !login.urls.iter().any(|url| passkeys.contains(url))
                && !codes.contains(&item.title.trim().to_lowercase())
        })
        .map(|item| Subject::Item(item.id))
        .collect();
    if !subjects.is_empty() {
        out.push(Finding { kind: FindingKind::MissingSecondFactor, severity: Severity::Advice, subjects });
    }
}

fn identity_expiries(identities: &[Identity], now: Millis, out: &mut Vec<Finding>) {
    let soon = now.plus_days(EXPIRING_WITHIN_DAYS);
    // Une identité remplacée ou révoquée a le droit d'être expirée.
    for identity in identities.iter().filter(|i| i.status == IdentityStatus::Active) {
        let subject = Subject::Identity(identity.id);
        match identity.expires_at {
            Some(date) if date <= now => {
                out.push(one(FindingKind::IdentityExpired, Severity::High, subject));
            }
            Some(date) if date <= soon => out.push(one(FindingKind::ExpiringSoon, Severity::Low, subject)),
            _ => {}
        }
    }
}

fn key_flaws(
    items: &[&Item],
    identities: &[Identity],
    flaws: impl Fn(KeyHolder<'_>) -> Vec<KeyFlaw>,
    out: &mut Vec<Finding>,
) {
    let keys = items.iter().filter(|i| matches!(i.payload, Payload::SshKey(_) | Payload::Certificate(_)));
    let keys = keys.map(|item| (Subject::Item(item.id), KeyHolder::Item(item)));
    let own = identities.iter().filter(|identity| identity.status == IdentityStatus::Active);
    let own = own.map(|identity| (Subject::Identity(identity.id), KeyHolder::Identity(identity)));
    for (subject, holder) in keys.chain(own) {
        let flaws = flaws(holder);
        for (flaw, kind, severity) in [
            (KeyFlaw::Weak, FindingKind::WeakKey, Severity::High),
            (KeyFlaw::NotYetValid, FindingKind::NotYetValid, Severity::Advice),
        ] {
            if flaws.contains(&flaw) {
                out.push(one(kind, severity, subject));
            }
        }
    }
}

/// Les listes de codes de secours à refaire. Une liste qui n'a jamais eu qu'un ou deux codes, dont aucun n'a
/// servi, n'a rien d'épuisé.
fn recovery_codes(items: &[&Item], out: &mut Vec<Finding>) {
    for item in items {
        let Payload::Recovery(recovery) = &item.payload else { continue };
        let left = recovery.codes.iter().filter(|code| code.used_at.is_none()).count();
        if left <= RECOVERY_CODES_LOW && left < recovery.codes.len() {
            out.push(one(FindingKind::RecoveryCodesLow, Severity::Advice, Subject::Item(item.id)));
        }
    }
}

fn unverified_contacts(contacts: &[Contact], out: &mut Vec<Finding>) {
    for contact in contacts.iter().filter(|c| c.status == ContactStatus::Unverified) {
        out.push(one(FindingKind::UnverifiedContact, Severity::Low, Subject::Contact(contact.id)));
    }
}

fn backup_state(
    items: &[Item],
    identities: &[Identity],
    contacts: &[Contact],
    backups: &[BackupRecord],
    now: Millis,
    out: &mut Vec<Finding>,
) {
    let kept: Vec<&Item> = items.iter().filter(|item| item.trashed_at.is_none()).collect();
    if kept.is_empty() && identities.is_empty() && contacts.is_empty() {
        return;
    }
    let Some(last) = last_complete(backups) else {
        out.push(Finding {
            kind: FindingKind::BackupMissing,
            severity: Severity::High,
            subjects: Vec::new(),
        });
        return;
    };
    let subject = Subject::Backup(last.id);
    if older_than(last.created_at, BACKUP_MAX_AGE_DAYS, now) {
        out.push(one(FindingKind::BackupStale, Severity::Medium, subject));
    }
    if last.verified_at.is_none() {
        out.push(one(FindingKind::BackupUnverified, Severity::Medium, subject));
    }

    let since = |date: Millis| date > last.created_at;
    let changed = |identity: &Identity| match &identity.status {
        IdentityStatus::Active => since(identity.created_at),
        IdentityStatus::Rotated { at, .. } | IdentityStatus::Revoked { at, .. } => since(*at),
    };
    let subjects: Vec<Subject> = kept
        .iter()
        .filter(|item| since(item.updated_at))
        .map(|item| Subject::Item(item.id))
        .chain(identities.iter().filter(|i| changed(i)).map(|i| Subject::Identity(i.id)))
        .chain(contacts.iter().filter(|c| since(c.updated_at)).map(|c| Subject::Contact(c.id)))
        .collect();
    if !subjects.is_empty() {
        out.push(Finding { kind: FindingKind::BackupOutdated, severity: Severity::Low, subjects });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_domain::{
        ApiSecret, Certificate, Id, IdentityType, Login, Otp, Passkey, Payment, PublicKey,
        PublicKeyAlgorithm, RecoveryCode, RecoveryCodes, SshKey,
    };
    use keyforge_testkit::{NOW, login, note};

    /// Une mesure simple : 4 bits par caractère.
    fn bits(password: &str) -> f64 {
        password.chars().count() as f64 * 4.0
    }

    /// Aucune clé à reprocher.
    fn sound(_: KeyHolder<'_>) -> Vec<KeyFlaw> {
        Vec::new()
    }

    fn ago(days: u64) -> Millis {
        Millis(NOW.0 - days * Millis::DAY)
    }

    fn backup(created_at: Millis, mode: BackupMode, verified_at: Option<Millis>) -> BackupRecord {
        BackupRecord {
            id: Id::random(),
            created_at,
            mode,
            items: 1,
            size: 1,
            sha256: "x".into(),
            verified_at,
        }
    }

    /// Une sauvegarde irréprochable.
    fn good_backup() -> BackupRecord {
        backup(NOW, BackupMode::Complete, Some(NOW))
    }

    fn identity(expires_at: Option<Millis>, status: IdentityStatus) -> Identity {
        Identity {
            id: Id::random(),
            name: "iPhone".into(),
            identity_type: IdentityType::Signing,
            public_keys: vec![PublicKey { algorithm: PublicKeyAlgorithm::Ed25519, bytes: vec![1; 32] }],
            private_keys: vec![],
            fingerprint: "ABCD".into(),
            created_at: ago(10),
            expires_at,
            status,
            protocol_version: 1,
        }
    }

    fn contact(status: ContactStatus) -> Contact {
        Contact {
            id: Id::random(),
            name: "Zoé".into(),
            bundle: vec![1],
            bundle_at: None,
            fingerprint: "ABCD".into(),
            status,
            verified_at: None,
            signing_key: None,
            created_at: ago(1),
            updated_at: ago(1),
        }
    }

    fn check(items: &[Item]) -> Report {
        audit(items, &[], &[], &[good_backup()], NOW, bits, sound)
    }

    fn kinds(report: &Report) -> Vec<FindingKind> {
        report.findings.iter().map(|f| f.kind).collect()
    }

    fn modified(mut item: Item, change: impl FnOnce(&mut Item)) -> Item {
        change(&mut item);
        item
    }

    #[test]
    fn coffre_vide() {
        let report = audit(&[], &[], &[], &[], NOW, bits, sound);
        assert_eq!((report.score, report.findings.len()), (None, 0));
        assert_eq!(report.leaks, LeakStatus::NotCheckableOffline);
        assert!(report.leaks.message().contains("non vérifiables hors ligne"));
        // Un coffre dont tout est dans la corbeille est vide aussi.
        let trashed = modified(login(Id::random(), "x", "", "1234", ""), |i| i.trashed_at = Some(NOW));
        assert_eq!(audit(&[trashed], &[], &[], &[], NOW, bits, sound).score, None);
    }

    #[test]
    fn coffre_irreprochable() {
        let v = Id::random();
        let report = check(&[login(v, "Banque", "moi", "correct cheval agrafe", ""), note(v, "Mémo", "x")]);
        assert_eq!(report.score.unwrap().value, 100);
        assert!(report.findings.is_empty());
        assert_eq!((report.items, report.passwords), (2, 1));
    }

    #[test]
    fn archives_et_corbeille_ne_comptent_pas() {
        let v = Id::random();
        let alone = login(v, "A", "", "identique-partout", "");
        let archived = modified(alone.clone(), |i| {
            i.id = Id::random();
            i.archived = true;
        });
        let trashed = modified(alone.clone(), |i| {
            i.id = Id::random();
            i.trashed_at = Some(NOW);
        });
        assert!(check(&[alone, archived, trashed]).findings.is_empty());
    }

    #[test]
    fn le_rapport_ne_contient_aucun_secret() {
        let v = Id::random();
        let items = [
            login(v, "Titre", "nom", "motdepasse1", "http://site.fr"),
            login(v, "Titre", "nom", "motdepasse1", "http://site.fr"),
            login(v, "Titre", "nom", "Motdepasse2", "http://site.fr"),
        ];
        let report = check(&items);
        assert_eq!(report.of_kind(FindingKind::ReusedPassword).count(), 1);
        assert_eq!(report.of_kind(FindingKind::SimilarPassword).count(), 1);
        let text = format!("{report:?}{}", serde_json::to_string(&report).unwrap()).to_lowercase();
        for secret in ["motdepasse", "titre", "site.fr", "nom\""] {
            assert!(!text.contains(secret), "{secret}");
        }
        assert_eq!(serde_json::from_str::<Report>(&serde_json::to_string(&report).unwrap()).unwrap(), report);
        assert_eq!(report.about(Subject::Item(items[2].id)).count(), 3);
    }

    #[test]
    fn mots_de_passe_anciens() {
        let v = Id::random();
        let aged = |created: u64, changed: Option<u64>| {
            modified(login(v, "x", "", "un mot de passe long", ""), |i| {
                i.created_at = ago(created);
                let Payload::Login(l) = &mut i.payload else { panic!("type") };
                l.password_changed_at = changed.map(ago);
                l.password = format!("un mot de passe long {created} {changed:?} fin").as_str().into();
            })
        };
        assert_eq!(kinds(&check(&[aged(366, None)])), [FindingKind::OldPassword]);
        assert!(check(&[aged(365, None), aged(900, Some(10))]).findings.is_empty());
        assert_eq!(kinds(&check(&[aged(900, Some(400))])), [FindingKind::OldPassword]);
    }

    #[test]
    fn echeances() {
        let v = Id::random();
        let item = |payload| modified(Item::new(v, "x", payload, ago(100)), |_| {});
        let certificate = |date| {
            item(Payload::Certificate(Certificate { not_after: Some(date), ..Certificate::default() }))
        };
        let card = |month, year| {
            let card = Payment { expiry_month: month, expiry_year: year, ..Payment::default() };
            item(Payload::Payment(card))
        };
        let api = |days| {
            item(Payload::ApiSecret(ApiSecret { rotate_every_days: Some(days), ..ApiSecret::default() }))
        };
        let chosen = |item, date| modified(item, |i: &mut Item| i.expires_at = Some(date));
        let later = NOW.plus_days(200);
        for (item, expected) in [
            (certificate(NOW), vec![FindingKind::CertificateExpired]),
            (certificate(NOW.plus_days(30)), vec![FindingKind::ExpiringSoon]),
            (certificate(NOW.plus_days(31)), vec![]),
            // NOW est le 1er janvier 2027 : une carte de décembre 2026 vient d'expirer.
            (card(12, 2026), vec![FindingKind::Expired]),
            (card(1, 2027), vec![]),
            (card(0, 0), vec![]),
            (api(90), vec![FindingKind::RotationDue]),
            (api(110), vec![FindingKind::ExpiringSoon]),
            (api(u32::MAX), vec![]),
            (api(0), vec![]),
            (chosen(api(0), NOW.plus_days(5)), vec![FindingKind::ExpiringSoon]),
            (chosen(note(v, "x", "x"), NOW), vec![FindingKind::Expired]),
            (chosen(card(12, 2026), NOW), vec![FindingKind::Expired]),
            (chosen(api(90), NOW), vec![FindingKind::Expired, FindingKind::RotationDue]),
            (chosen(api(110), later), vec![FindingKind::ExpiringSoon]),
        ] {
            assert_eq!(kinds(&check(&[item])), expected);
        }
    }

    #[test]
    fn sites_et_second_facteur() {
        let v = Id::random();
        let account = |title: &str, url: &str| login(v, title, "moi", &format!("solide {title} {url}"), url);
        let with_code = modified(account("Avec code", "code.fr"), |i| {
            let Payload::Login(l) = &mut i.payload else { panic!("type") };
            l.otp = Some("otpauth://totp/x?secret=JBSWY3DP".into());
        });
        let passkey = Passkey { relying_party: "passkey.fr".into(), ..Passkey::default() };
        let items = [
            account("Banque", "http://banque.fr"),
            account("Box", "http://192.168.1.1"),
            with_code,
            account("Passkey", "https://compte.passkey.fr/login"),
            account("Forum", "forum.fr"),
            account("Sans site", ""),
            Item::new(v, "x", Payload::Passkey(passkey), NOW),
            Item::new(v, " forum ", Payload::Otp(Otp { uri: "JBSWY3DPEHPK3PXP".into() }), NOW),
        ];
        let report = check(&items);
        assert_eq!(kinds(&report), [FindingKind::InsecureSite, FindingKind::MissingSecondFactor]);
        assert_eq!(report.findings[0].subjects, [Subject::Item(items[0].id)]);
        assert_eq!(report.findings[1].severity, Severity::Advice);
        assert_eq!(report.findings[1].subjects, [Subject::Item(items[0].id), Subject::Item(items[1].id)]);
        // L'absence de second facteur ne coûte rien.
        assert_eq!(report.score.unwrap().value, 99);
    }

    #[test]
    fn identites_et_contacts() {
        let identities = [
            identity(Some(NOW), IdentityStatus::Active),
            identity(Some(NOW.plus_days(5)), IdentityStatus::Active),
            identity(None, IdentityStatus::Active),
            identity(Some(ago(1)), IdentityStatus::Revoked { at: ago(5), reason: String::new() }),
        ];
        let contacts = [
            contact(ContactStatus::Unverified),
            contact(ContactStatus::Verified),
            contact(ContactStatus::Revoked),
        ];
        let report = audit(&[], &identities, &contacts, &[good_backup()], NOW, bits, sound);
        assert_eq!(
            report.findings.iter().map(|f| (f.kind, f.subjects.clone())).collect::<Vec<_>>(),
            [
                (FindingKind::IdentityExpired, vec![Subject::Identity(identities[0].id)]),
                (FindingKind::ExpiringSoon, vec![Subject::Identity(identities[1].id)]),
                (FindingKind::UnverifiedContact, vec![Subject::Contact(contacts[0].id)]),
            ]
        );
        assert_eq!(report.score.unwrap().value, 96);
    }

    #[test]
    fn cles_faibles_et_pas_encore_valables() {
        let v = Id::random();
        let certificate = || Item::new(v, "x", Payload::Certificate(Certificate::default()), NOW);
        let ssh = Item::new(v, "x", Payload::SshKey(SshKey::default()), NOW);
        let items = [
            certificate(),
            ssh,
            certificate(),
            modified(certificate(), |i| i.archived = true),
            modified(certificate(), |i| i.trashed_at = Some(NOW)),
            // Rien d'autre n'a de clé à juger.
            note(v, "x", "x"),
        ];
        let identities = [
            identity(None, IdentityStatus::Active),
            identity(None, IdentityStatus::Revoked { at: NOW, reason: String::new() }),
        ];
        let flaws = |holder: KeyHolder<'_>| match holder {
            KeyHolder::Item(item) if item.id == items[2].id => vec![KeyFlaw::NotYetValid],
            _ => vec![KeyFlaw::Weak],
        };
        let report = audit(&items, &identities, &[], &[good_backup()], NOW, bits, flaws);
        let weak: Vec<Subject> =
            report.of_kind(FindingKind::WeakKey).flat_map(|f| f.subjects.clone()).collect();
        assert_eq!(weak.len(), 3);
        for subject in
            [Subject::Item(items[0].id), Subject::Item(items[1].id), Subject::Identity(identities[0].id)]
        {
            assert!(weak.contains(&subject));
        }
        let early: Vec<_> = report.of_kind(FindingKind::NotYetValid).collect();
        assert_eq!((early.len(), early[0].severity), (1, Severity::Advice));
        assert_eq!(early[0].subjects, [Subject::Item(items[2].id)]);
        // Le conseil ne coûte rien ; les clés ne passent pas le plafond des échéances.
        assert_eq!(report.findings.len(), 4);
        assert_eq!(report.score.unwrap().value, 91);
    }

    #[test]
    fn codes_de_secours() {
        let list = |used: usize, left: usize| {
            let code = |used_at| RecoveryCode { code: "1111-2222".into(), used_at };
            let codes = (0..used).map(|_| code(Some(NOW))).chain((0..left).map(|_| code(None))).collect();
            let codes = RecoveryCodes { service: "Banque".into(), codes };
            Item::new(Id::random(), "x", Payload::Recovery(codes), NOW)
        };
        for (used, left, low) in [
            (8, 0, true),
            (1, 0, true),
            (6, 2, true),
            (1, 1, true),
            (5, 3, false),
            // Jamais entamée, si courte soit-elle ; ou vide.
            (0, 1, false),
            (0, 2, false),
            (0, 0, false),
        ] {
            let item = list(used, left);
            let report = check(std::slice::from_ref(&item));
            let expected = if low { vec![FindingKind::RecoveryCodesLow] } else { vec![] };
            assert_eq!(kinds(&report), expected, "{used} utilisés, {left} encore valables");
            assert_eq!(report.score.unwrap().value, 100);
            if low {
                assert_eq!(report.findings[0].subjects, [Subject::Item(item.id)]);
            }
        }
        assert!(check(&[modified(list(8, 0), |i| i.archived = true)]).findings.is_empty());
    }

    #[test]
    fn secrets_de_developpement() {
        let project = Some(Id::random());
        let secret = |environment: &str, value: &str| {
            let api = ApiSecret {
                name: "DB_PASSWORD".into(),
                value: value.into(),
                environment: environment.into(),
                project,
                ..ApiSecret::default()
            };
            Item::new(Id::random(), "x", Payload::ApiSecret(api), NOW)
        };
        let items = [secret("production", "admin"), secret("test", "admin")];
        let report = check(&items);
        let found = [FindingKind::WeakSecret, FindingKind::WeakSecret, FindingKind::SharedSecret];
        assert_eq!(kinds(&report), found);
        assert_eq!(report.score.as_ref().unwrap().value, 100 - 20 - 3);
        // Ce ne sont pas des mots de passe, et le rapport n'en dit rien.
        assert_eq!((report.items, report.passwords), (2, 0));
        let text = format!("{report:?}").to_lowercase();
        assert!(!text.contains("admin") && !text.contains("db_password"));
        assert!(
            check(&[modified(items[0].clone(), |i| i.archived = true), items[1].clone()])
                .of_kind(FindingKind::SharedSecret)
                .next()
                .is_none()
        );
    }

    #[test]
    fn sauvegardes() {
        let v = Id::random();
        let old = |days| modified(note(v, "x", "x"), |i| i.updated_at = ago(days));
        let state = |items: &[Item], backups: &[BackupRecord]| {
            kinds(&audit(items, &[], &[], backups, NOW, bits, sound))
        };
        let full = |days, verified: bool| backup(ago(days), BackupMode::Complete, verified.then_some(NOW));

        assert_eq!(state(&[old(50)], &[]), [FindingKind::BackupMissing]);
        // Une sauvegarde partielle, même récente, ne remplace pas une complète.
        let partial = backup(NOW, BackupMode::Selective, Some(NOW));
        assert_eq!(state(&[old(50)], std::slice::from_ref(&partial)), [FindingKind::BackupMissing]);
        assert!(state(&[old(50)], &[full(30, true)]).is_empty());
        assert_eq!(state(&[old(50)], &[full(31, true)]), [FindingKind::BackupStale]);
        assert_eq!(state(&[old(50)], &[full(1, false)]), [FindingKind::BackupUnverified]);
        assert_eq!(state(&[old(2)], &[full(3, true), partial]), [FindingKind::BackupOutdated]);
        // C'est la dernière qui compte.
        assert!(state(&[old(50)], &[full(1, true), full(90, false)]).is_empty());
        assert_eq!(
            state(&[old(2)], &[backup(ago(40), BackupMode::Archive, None)]),
            [FindingKind::BackupStale, FindingKind::BackupUnverified, FindingKind::BackupOutdated]
        );
        // Une entrée archivée doit être sauvegardée ; la corbeille, non.
        let archived = modified(old(2), |i| i.archived = true);
        assert_eq!(state(&[archived], &[full(3, true)]), [FindingKind::BackupOutdated]);
        let trashed = modified(old(2), |i| i.trashed_at = Some(ago(2)));
        assert!(state(&[old(50), trashed], &[full(3, true)]).is_empty());
        // Une identité remplacée depuis la sauvegarde est un changement.
        let rotated = identity(None, IdentityStatus::Rotated { at: ago(1), by: Id::random() });
        let report = audit(&[old(50)], &[rotated], &[], &[full(3, true)], NOW, bits, sound);
        assert_eq!(kinds(&report), [FindingKind::BackupOutdated]);
    }

    #[test]
    fn horloge_reculee_et_dates_extremes() {
        let v = Id::random();
        let item = modified(login(v, "x", "", "un mot de passe long", ""), |i| {
            i.created_at = Millis(u64::MAX);
            i.updated_at = Millis(0);
            i.expires_at = Some(Millis(u64::MAX));
        });
        let backup = backup(Millis(u64::MAX), BackupMode::Complete, Some(NOW));
        let report =
            audit(std::slice::from_ref(&item), &[], &[], std::slice::from_ref(&backup), NOW, bits, sound);
        assert!(report.findings.is_empty());
        let _ = audit(&[item], &[], &[], &[backup], Millis(u64::MAX), bits, sound);
    }

    #[test]
    fn constats_tries_et_deterministes() {
        let v = Id::random();
        let mut items: Vec<Item> = (0..30)
            .map(|i| login(v, "x", "", ["aaaa1", "aaaa2", "bbbbbbbb"][i % 3], "http://a.fr"))
            .collect();
        let report = check(&items);
        assert!(report.findings.is_sorted_by_key(|f| Reverse(f.severity)));
        items.reverse();
        let other = check(&items);
        assert_eq!(report.score, other.score);
        assert_eq!(kinds(&report), kinds(&other));
        let empty_login = Item::new(v, "x", Payload::Login(Login::default()), NOW);
        assert!(check(&[empty_login]).findings.is_empty());
    }
}
