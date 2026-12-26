//! Ce qu'il faut rappeler plus tard, coffre fermé : des jours, et rien d'autre.
//!
//! Un rappel sort du coffre, dans les notifications d'iOS. Il ne porte donc ni titre, ni site, ni
//! identifiant, ni nombre : un jour du calendrier et la nature de ce qui y tombe. L'app écrit une phrase aussi
//! neutre, et choisit l'heure.

use crate::FindingKind;
use crate::audit::{BACKUP_MAX_AGE_DAYS, EXPIRING_WITHIN_DAYS, last_complete, own_deadline};
use keyforge_domain::{BackupRecord, Contact, Identity, IdentityStatus, Item, Millis, Vault};
use std::collections::{BTreeMap, BTreeSet};

/// Le nombre de jours rendus au plus, les plus proches : iOS ne garde que 64 notifications par app.
pub const REMINDER_DAYS_MAX: usize = 64;

/// Les jours d'avance du second rappel d'une échéance ; le premier est à [`EXPIRING_WITHIN_DAYS`].
const WEEK: u64 = 7;

/// Ce qu'il y a à rappeler, sans dire de quoi il s'agit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ReminderKind {
    /// Une échéance tombe ce jour-là.
    ExpiresToday,
    /// Une échéance tombe sept jours plus tard.
    ExpiresInWeek,
    /// Une échéance tombe trente jours plus tard.
    ExpiresInMonth,
    /// Une clé est à renouveler, d'après le rythme choisi.
    RotationDue,
    /// La dernière sauvegarde complète a plus de trente jours, ou il n'y en a toujours pas.
    BackupDue,
}

/// Un jour du calendrier grégorien, à l'heure locale : le même quelle que soit l'heure où l'on rappelle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CivilDay {
    /// L'année.
    pub year: u32,
    /// Le mois, de 1 à 12.
    pub month: u8,
    /// Le jour du mois, de 1 à 31.
    pub day: u8,
}

/// Un jour où rappeler quelque chose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReminderDay {
    /// Lequel.
    pub day: CivilDay,
    /// Quoi, chaque nature une seule fois.
    pub kinds: Vec<ReminderKind>,
}

/// Le décalage de l'heure locale à partir d'un instant. Le passage à l'heure d'été en change : avec un seul
/// décalage, une échéance choisie en hiver pour l'été serait rappelée la veille.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoneShift {
    /// À partir de quand.
    pub from: Millis,
    /// Le décalage avec UTC, en minutes.
    pub utc_offset_minutes: i32,
}

/// Les rappels d'un coffre ouvert, du jour de `now` au plus lointain : [`REMINDER_DAYS_MAX`] jours au plus.
///
/// - Une échéance (choisie, d'un certificat, d'une carte, d'une identité en service) : trente jours avant, sept
///   jours avant, et le jour même.
/// - Un renouvellement prévu : le jour dit.
/// - Une sauvegarde complète : quand elle dépasse trente jours, comme dans l'audit, puis tous les trente jours ;
///   seul le prochain rappel est rendu. Sans aucune, ils se comptent depuis la création du premier coffre.
///
/// Ce qui est déjà passé n'est pas rendu, et ce qui est archivé ou dans la corbeille ne compte pas. `zone` : les
/// décalages de l'heure locale ; le premier vaut aussi pour ce qui le précède, et une liste vide veut dire UTC.
pub fn reminders(
    items: &[Item],
    identities: &[Identity],
    contacts: &[Contact],
    vaults: &[Vault],
    backups: &[BackupRecord],
    now: Millis,
    zone: &[ZoneShift],
) -> Vec<ReminderDay> {
    let zone = Zone::new(zone);
    let today = zone.day_of(now);
    let mut days: BTreeMap<i64, BTreeSet<ReminderKind>> = BTreeMap::new();
    let mut add = |day: i64, kind| {
        if day >= today {
            days.entry(day).or_default().insert(kind);
        }
    };

    let mut expiries: Vec<Millis> = Vec::new();
    for item in items.iter().filter(|item| item.is_active()) {
        let (due, kind, _) = own_deadline(item);
        match due {
            Some(due) if kind == FindingKind::RotationDue => add(zone.day_of(due), ReminderKind::RotationDue),
            due => expiries.extend(due),
        }
        expiries.extend(item.expires_at);
    }
    let active = identities.iter().filter(|identity| identity.status == IdentityStatus::Active);
    expiries.extend(active.filter_map(|identity| identity.expires_at));
    for day in expiries.into_iter().map(|at| zone.day_of(at)) {
        add(day, ReminderKind::ExpiresToday);
        add(day - in_days(WEEK), ReminderKind::ExpiresInWeek);
        add(day - in_days(EXPIRING_WITHIN_DAYS), ReminderKind::ExpiresInMonth);
    }

    let anything = items.iter().any(|item| item.trashed_at.is_none());
    if anything || !identities.is_empty() || !contacts.is_empty() {
        let since = last_complete(backups).map(|backup| backup.created_at);
        if let Some(since) = since.or_else(|| vaults.iter().map(|vault| vault.created_at).min()) {
            let period = in_days(BACKUP_MAX_AGE_DAYS);
            // Une date d'après aujourd'hui vient d'une horloge fausse.
            let since = zone.day_of(since).min(today);
            // Le lendemain des trente jours : à toute heure de ce jour-là, l'audit dit la même chose.
            let first = since + period + 1;
            let late = (today - first).max(0);
            add(first + (late + period - 1) / period * period, ReminderKind::BackupDue);
        }
    }

    let days = days.into_iter().take(REMINDER_DAYS_MAX);
    days.map(|(day, kinds)| ReminderDay { day: civil(day), kinds: kinds.into_iter().collect() }).collect()
}

fn in_days(days: u64) -> i64 {
    i64::try_from(days).unwrap_or(i64::MAX)
}

/// Les décalages, dans l'ordre.
struct Zone(Vec<ZoneShift>);

impl Zone {
    fn new(shifts: &[ZoneShift]) -> Self {
        let mut shifts = shifts.to_vec();
        shifts.sort_by_key(|shift| shift.from);
        Zone(shifts)
    }

    /// Le rang du jour local de `at`, depuis le 1er janvier 1970.
    fn day_of(&self, at: Millis) -> i64 {
        let current = self.0.iter().rev().find(|shift| shift.from <= at).or_else(|| self.0.first());
        let offset = current.map_or(0, |shift| i64::from(shift.utc_offset_minutes)) * 60_000;
        let local = i64::try_from(at.0).unwrap_or(i64::MAX).saturating_add(offset);
        local.div_euclid(in_days(Millis::DAY))
    }
}

/// Le jour du calendrier (algorithme civil de Howard Hinnant).
fn civil(days: i64) -> CivilDay {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let of_era = shifted.rem_euclid(146_097);
    let year_of_era = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 { shifted_month + 3 } else { shifted_month - 9 };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    CivilDay {
        year: u32::try_from(year).unwrap_or(0),
        month: u8::try_from(month).unwrap_or(1),
        day: u8::try_from(day).unwrap_or(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_domain::{
        ApiSecret, BackupMode, Certificate, Id, IdentityType, Payload, Payment, PublicKey, PublicKeyAlgorithm,
    };
    use keyforge_testkit::{NOW, note};
    use proptest::prelude::*;

    const PARIS: [ZoneShift; 3] = [
        ZoneShift { from: Millis(0), utc_offset_minutes: 60 },
        // Du 28 mars au 31 octobre 2027.
        ZoneShift { from: Millis(1_806_195_600_000), utc_offset_minutes: 120 },
        ZoneShift { from: Millis(1_824_944_400_000), utc_offset_minutes: 60 },
    ];

    fn day(year: u32, month: u8, day: u8) -> CivilDay {
        CivilDay { year, month, day }
    }

    fn expiring(at: Millis) -> Item {
        let mut item = note(Id::random(), "Titre", "x");
        item.expires_at = Some(at);
        item
    }

    fn backup(created_at: Millis, mode: BackupMode) -> BackupRecord {
        BackupRecord {
            id: Id::random(),
            created_at,
            mode,
            items: 1,
            size: 1,
            sha256: "x".into(),
            verified_at: None,
        }
    }

    fn ago(days: u64) -> Millis {
        Millis(NOW.0 - days * Millis::DAY)
    }

    fn at(item: &Item, now: Millis, zone: &[ZoneShift]) -> Vec<(CivilDay, Vec<ReminderKind>)> {
        let days = reminders(std::slice::from_ref(item), &[], &[], &[], &[], now, zone);
        days.into_iter().map(|reminder| (reminder.day, reminder.kinds)).collect()
    }

    /// NOW est le 1er janvier 2027, à minuit UTC.
    #[test]
    fn trente_jours_sept_jours_et_le_jour_meme() {
        use ReminderKind::{ExpiresInMonth, ExpiresInWeek, ExpiresToday};
        let far = expiring(NOW.plus_days(58));
        assert_eq!(
            at(&far, NOW, &[]),
            [
                (day(2027, 1, 29), vec![ExpiresInMonth]),
                (day(2027, 2, 21), vec![ExpiresInWeek]),
                (day(2027, 2, 28), vec![ExpiresToday]),
            ]
        );
        // Ce qui est passé ne se rappelle plus ; aujourd'hui compte encore.
        let left = |days: u64| at(&expiring(NOW.plus_days(days)), NOW, &[]).len();
        assert_eq!([left(31), left(30), left(29), left(7), left(6), left(0)], [3, 3, 2, 2, 1, 1]);
        assert!(at(&expiring(ago(1)), NOW, &[]).is_empty());
        for gone in [
            Item { archived: true, ..expiring(NOW.plus_days(58)) },
            Item { trashed_at: Some(NOW), ..expiring(NOW.plus_days(58)) },
        ] {
            assert!(at(&gone, NOW, &[]).is_empty());
        }
    }

    #[test]
    fn chaque_sorte_d_echeance() {
        use ReminderKind::{ExpiresToday, RotationDue};
        let item = |payload| Item::new(Id::random(), "x", payload, ago(10));
        let last = |item: &Item| at(item, NOW, &[]).last().cloned();
        let soon = Some(NOW.plus_days(3));
        let certificate =
            item(Payload::Certificate(Certificate { not_after: soon, ..Certificate::default() }));
        assert_eq!(last(&certificate), Some((day(2027, 1, 4), vec![ExpiresToday])));
        let card =
            item(Payload::Payment(Payment { expiry_month: 1, expiry_year: 2027, ..Payment::default() }));
        assert_eq!(last(&card), Some((day(2027, 2, 1), vec![ExpiresToday])));
        // Un renouvellement ne se rappelle que le jour dit ; une échéance choisie s'y ajoute.
        let api = ApiSecret { rotate_every_days: Some(13), ..ApiSecret::default() };
        let mut key = item(Payload::ApiSecret(api));
        assert_eq!(at(&key, NOW, &[]), [(day(2027, 1, 4), vec![RotationDue])]);
        key.expires_at = soon;
        assert_eq!(last(&key), Some((day(2027, 1, 4), vec![ExpiresToday, RotationDue])));
        let never = ApiSecret { rotate_every_days: Some(0), ..ApiSecret::default() };
        assert!(at(&item(Payload::ApiSecret(never)), NOW, &[]).is_empty());

        let identity = |status| Identity {
            id: Id::random(),
            name: "iPhone".into(),
            identity_type: IdentityType::Signing,
            public_keys: vec![PublicKey { algorithm: PublicKeyAlgorithm::Ed25519, bytes: vec![1; 32] }],
            private_keys: vec![],
            fingerprint: "ABCD".into(),
            created_at: ago(10),
            expires_at: soon,
            status,
            protocol_version: 1,
        };
        let of = |status| reminders(&[], &[identity(status)], &[], &[], &[], NOW, &[]);
        assert_eq!(
            of(IdentityStatus::Active),
            [ReminderDay { day: day(2027, 1, 4), kinds: vec![ExpiresToday] }]
        );
        assert!(of(IdentityStatus::Revoked { at: NOW, reason: String::new() }).is_empty());
    }

    /// Une date choisie est un minuit local : l'heure d'été ne doit pas la ramener à la veille.
    #[test]
    fn le_jour_est_celui_de_l_utilisateur() {
        // Le 10 mai 2027 à minuit, heure de Paris : le 9 à 22 h UTC.
        let item = expiring(Millis(1_809_900_000_000));
        let last = |zone: &[ZoneShift]| at(&item, NOW, zone).last().unwrap().0;
        assert_eq!(last(&PARIS), day(2027, 5, 10));
        assert_eq!(last(&[]), day(2027, 5, 9));
        let mut shuffled = PARIS;
        shuffled.reverse();
        assert_eq!(last(&shuffled), day(2027, 5, 10));
        // À l'ouest, aujourd'hui est encore hier.
        let new_york = [ZoneShift { from: NOW, utc_offset_minutes: -300 }];
        assert_eq!(
            at(&expiring(NOW), NOW, &new_york),
            [(day(2026, 12, 31), vec![ReminderKind::ExpiresToday])]
        );
    }

    #[test]
    fn un_jour_groupe_tout_ce_qui_y_tombe() {
        use ReminderKind::{ExpiresInMonth, ExpiresInWeek, ExpiresToday};
        let days = |all: &[u64]| {
            let items: Vec<Item> = all.iter().map(|days| expiring(NOW.plus_days(*days))).collect();
            reminders(&items, &[], &[], &[], &[], NOW, &[])
        };
        let grouped = days(&[40, 17, 10, 10]);
        let tenth = grouped.iter().find(|reminder| reminder.day == day(2027, 1, 11)).unwrap();
        assert_eq!(tenth.kinds, [ExpiresToday, ExpiresInWeek, ExpiresInMonth]);
        assert!(grouped.is_sorted_by_key(|reminder| reminder.day));
        // Au plus 64 jours, les plus proches.
        let many = days(&(0..200).map(|i| 100 + i * 40).collect::<Vec<_>>());
        assert_eq!((many.len(), many[0].day), (REMINDER_DAYS_MAX, day(2027, 3, 12)));
    }

    #[test]
    fn age_de_la_sauvegarde() {
        let entry = note(Id::random(), "x", "x");
        let vault = |created_at| Vault { created_at, ..Vault::new("Perso", NOW) };
        let due = |backups: &[BackupRecord], vaults: &[Vault]| {
            let items = std::slice::from_ref(&entry);
            let days = reminders(items, &[], &[], vaults, backups, NOW, &[]);
            assert!(days.iter().all(|reminder| reminder.kinds == [ReminderKind::BackupDue]));
            days.into_iter().map(|reminder| reminder.day).collect::<Vec<_>>()
        };
        let full = |days| backup(ago(days), BackupMode::Complete);
        assert_eq!(due(&[full(0)], &[]), [day(2027, 2, 1)]);
        assert_eq!(due(&[full(30)], &[]), [day(2027, 1, 2)]);
        assert_eq!(due(&[full(31)], &[]), [day(2027, 1, 1)]);
        // En retard : le rappel revient tous les trente jours.
        assert_eq!(due(&[full(32)], &[]), [day(2027, 1, 30)]);
        assert_eq!(due(&[full(61)], &[]), [day(2027, 1, 1)]);
        // C'est la dernière complète qui compte ; une date à venir vient d'une horloge fausse.
        assert_eq!(due(&[full(20), full(90), backup(NOW, BackupMode::Selective)], &[]), [day(2027, 1, 12)]);
        assert_eq!(due(&[backup(Millis(u64::MAX), BackupMode::Archive)], &[]), [day(2027, 2, 1)]);
        // Jamais sauvegardé : depuis le premier coffre.
        assert_eq!(due(&[], &[vault(ago(1)), vault(ago(5))]), [day(2027, 1, 27)]);
        assert!(due(&[], &[]).is_empty());
        // Rien à sauvegarder.
        let trashed = Item { trashed_at: Some(NOW), ..entry.clone() };
        for items in [vec![], vec![trashed]] {
            assert!(reminders(&items, &[], &[], &[vault(ago(5))], &[], NOW, &[]).is_empty());
        }
    }

    #[test]
    fn jours_du_calendrier() {
        for (days, expected) in [
            (-1, day(1969, 12, 31)),
            (0, day(1970, 1, 1)),
            (59, day(1970, 3, 1)),
            (11_016, day(2000, 2, 29)),
            (20_820, day(2027, 1, 2)),
            (47_540, day(2100, 2, 28)),
            (47_541, day(2100, 3, 1)),
        ] {
            assert_eq!(civil(days), expected);
        }
    }

    proptest! {
        #[test]
        fn dates_extremes_sans_panique(at_ms in any::<u64>(), now in any::<u64>(), from in any::<u64>(), offset in -840i32..=840) {
            let zone = [ZoneShift { from: Millis(from), utc_offset_minutes: offset }];
            let vault = Vault { created_at: Millis(at_ms), ..Vault::new("x", NOW) };
            let days = reminders(&[expiring(Millis(at_ms))], &[], &[], &[vault], &[], Millis(now), &zone);
            prop_assert!(days.len() <= 4);
            let valid = |day: CivilDay| (1..=12).contains(&day.month) && (1..=31).contains(&day.day);
            let all_valid = days.iter().all(|reminder| valid(reminder.day));
            prop_assert!(all_valid);
        }
    }
}
