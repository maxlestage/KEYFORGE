use crate::code::{self, Algorithm, STEAM_LENGTH};
use crate::{AuthError, Result, base32, uri};
use keyforge_domain::{Item, Limits, Millis, Payload, SecretBytes, SecretString};
use subtle::{Choice, ConditionallySelectable, ConstantTimeEq};
use zeroize::Zeroizing;

/// L'écart maximal, en périodes de chaque côté, accepté par [`Otp::verify_at`].
pub const MAX_WINDOW: u32 = 10;
/// L'avance maximale, en codes, acceptée par [`Otp::verify_counter`].
pub const MAX_LOOK_AHEAD: u32 = 100;

/// La plus grande clé acceptée. Les sites en donnent de 10 à 64 octets.
const MAX_SECRET: usize = 4096;
/// En dessous de 80 bits, une clé saisie à la main est sans doute autre chose (un mot).
const MIN_TYPED_SECRET: usize = 10;

/// Ce qui fait changer le code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OtpKind {
    /// L'heure (TOTP, RFC 6238).
    Totp {
        /// La durée d'un code, en secondes (5 à 300).
        period: u32,
    },
    /// Un compteur (HOTP, RFC 4226).
    Hotp {
        /// Le compteur du prochain code.
        counter: u64,
    },
}

/// La forme du code affiché.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CodeFormat {
    /// Des chiffres.
    Decimal {
        /// Combien (6 à 8).
        digits: u8,
    },
    /// Cinq caractères de l'alphabet de Steam.
    Steam,
}

impl CodeFormat {
    /// Le nombre de caractères du code.
    pub fn length(self) -> u8 {
        match self {
            CodeFormat::Decimal { digits } => digits,
            CodeFormat::Steam => STEAM_LENGTH,
        }
    }
}

/// Un générateur de codes de validation. Toujours valide : il ne se construit que par
/// [`Otp::parse`] ou [`Otp::new`], qui vérifient les bornes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Otp {
    pub(crate) secret: SecretBytes,
    pub(crate) algorithm: Algorithm,
    pub(crate) format: CodeFormat,
    pub(crate) kind: OtpKind,
    pub(crate) issuer: String,
    pub(crate) account: String,
}

impl Otp {
    /// Un générateur à partir de ses paramètres. Refuse ce qu'un lien n'aurait pas le droit
    /// de dire : 6 à 8 chiffres, 5 à 300 secondes, SHA-1 et 30 secondes pour Steam.
    pub fn new(
        secret: SecretBytes,
        algorithm: Algorithm,
        format: CodeFormat,
        kind: OtpKind,
        issuer: &str,
        account: &str,
    ) -> Result<Self> {
        if secret.is_empty() {
            return Err(AuthError::InvalidSecret);
        }
        let (issuer, account) = (issuer.trim(), account.trim());
        if secret.len() > MAX_SECRET || issuer.len() > Limits::NAME || account.len() > Limits::NAME {
            return Err(AuthError::TooLarge);
        }
        match format {
            CodeFormat::Decimal { digits } if !(6..=8).contains(&digits) => {
                return Err(AuthError::InvalidParameter("nombre de chiffres"));
            }
            CodeFormat::Steam if algorithm != Algorithm::Sha1 || kind != (OtpKind::Totp { period: 30 }) => {
                return Err(AuthError::InvalidParameter("code Steam"));
            }
            _ => {}
        }
        if let OtpKind::Totp { period } = kind
            && !(5..=300).contains(&period)
        {
            return Err(AuthError::InvalidParameter("période"));
        }
        Ok(Otp { secret, algorithm, format, kind, issuer: issuer.into(), account: account.into() })
    }

    /// Un lien `otpauth://` (TOTP ou HOTP), un lien `steam://`, ou un secret en base32
    /// saisi à la main (au moins 80 bits).
    pub fn parse(text: &str) -> Result<Self> {
        let text = text.trim();
        if text.len() > Limits::SECRET {
            return Err(AuthError::TooLarge);
        }
        if uri::has_scheme(text, "otpauth:") {
            return uri::parse(text);
        }
        let (secret, format) = match uri::strip_scheme(text, "steam://") {
            Some(secret) => (secret, CodeFormat::Steam),
            None => (text, CodeFormat::Decimal { digits: 6 }),
        };
        let secret = typed_secret(secret)?;
        Self::new(secret, Algorithm::Sha1, format, OtpKind::Totp { period: 30 }, "", "")
    }

    /// Un générateur à partir d'une clé en base32 saisie à la main, quand le site donne ses autres
    /// paramètres à côté. Un lien est refusé : il a déjà les siens.
    pub fn from_key(
        key: &str,
        algorithm: Algorithm,
        format: CodeFormat,
        kind: OtpKind,
        issuer: &str,
        account: &str,
    ) -> Result<Self> {
        let key = key.trim();
        if key.len() > Limits::SECRET {
            return Err(AuthError::TooLarge);
        }
        Self::new(typed_secret(key)?, algorithm, format, kind, issuer, account)
    }

    /// Le générateur d'une entrée du coffre, s'il y en a un de valide.
    pub fn of_item(item: &Item) -> Option<Self> {
        let text = match &item.payload {
            Payload::Login(login) => login.otp.as_ref()?,
            Payload::Otp(otp) => &otp.uri,
            _ => return None,
        };
        Self::parse(text.expose()).ok()
    }

    /// Le lien `otpauth://` complet, compteur compris : ce que le coffre garde.
    /// [`Otp::parse`] le relit à l'identique.
    pub fn uri(&self) -> SecretString {
        uri::write(self)
    }

    /// Ce qui fait changer le code.
    pub fn kind(&self) -> OtpKind {
        self.kind
    }

    /// La forme du code.
    pub fn format(&self) -> CodeFormat {
        self.format
    }

    /// L'algorithme.
    pub fn algorithm(&self) -> Algorithm {
        self.algorithm
    }

    /// Le service (vide : inconnu).
    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    /// Le compte (vide : inconnu).
    pub fn account(&self) -> &str {
        &self.account
    }

    /// Le secret partagé avec le site.
    pub fn secret(&self) -> &SecretBytes {
        &self.secret
    }

    /// Le code valable à `now`. Un générateur à compteur répond
    /// [`AuthError::NotTimeBased`] : son code se demande avec [`Otp::next_hotp`].
    pub fn code_at(&self, now: Millis) -> Result<SecretString> {
        self.compute(now.seconds() / u64::from(self.period()?))
    }

    /// Le code à compteur suivant, et l'état à ranger dans le coffre **avant** de montrer le
    /// code : sinon le même code ressortirait la fois d'après, et le site le refuserait.
    ///
    /// Le dernier compteur possible (`u64::MAX`) ne sert jamais, faute d'état suivant.
    pub fn next_hotp(&self) -> Result<(SecretString, Otp)> {
        let counter = self.counter()?;
        let next = self.at_counter(counter.checked_add(1).ok_or(AuthError::CounterExhausted)?);
        Ok((self.compute(counter)?, next))
    }

    /// Les secondes avant le prochain code (de 1 à la période). `None` pour un générateur à
    /// compteur.
    pub fn seconds_remaining(&self, now: Millis) -> Option<u32> {
        let period = self.period().ok()?;
        // Le reste est plus petit que la période, donc tient dans un u32.
        let elapsed = u32::try_from(now.seconds() % u64::from(period)).unwrap_or(0);
        Some(period - elapsed)
    }

    /// Cherche `candidate` parmi les codes de `window` périodes avant à `window` périodes
    /// après `now`. Rend le numéro de la période reconnue, à garder pour refuser qu'un même
    /// code serve deux fois. Tous les codes de la fenêtre sont calculés et comparés en temps
    /// constant : la durée ne dit pas lequel a failli convenir.
    pub fn verify_at(&self, candidate: &str, now: Millis, window: u32) -> Result<Option<u64>> {
        if window > MAX_WINDOW {
            return Err(AuthError::InvalidParameter("fenêtre"));
        }
        let step = now.seconds() / u64::from(self.period()?);
        let window = u64::from(window);
        self.search(candidate, step.saturating_sub(window), step.saturating_add(window))
    }

    /// Cherche `candidate` parmi le prochain code et les `look_ahead` suivants (l'utilisateur
    /// a pu demander des codes sans s'en servir). Rend l'état à garder, placé juste après le
    /// code reconnu.
    pub fn verify_counter(&self, candidate: &str, look_ahead: u32) -> Result<Option<Otp>> {
        if look_ahead > MAX_LOOK_AHEAD {
            return Err(AuthError::InvalidParameter("fenêtre"));
        }
        let counter = self.counter()?;
        match self.search(candidate, counter, counter.saturating_add(u64::from(look_ahead)))? {
            Some(found) => {
                let next = found.checked_add(1).ok_or(AuthError::CounterExhausted)?;
                Ok(Some(self.at_counter(next)))
            }
            None => Ok(None),
        }
    }

    fn search(&self, candidate: &str, first: u64, last: u64) -> Result<Option<u64>> {
        // Les codes se recopient souvent en groupes, et ceux de Steam en minuscules.
        let mut typed = Zeroizing::new(String::with_capacity(candidate.len()));
        typed.extend(
            candidate.chars().filter(|c| !c.is_whitespace() && *c != '-').map(|c| c.to_ascii_uppercase()),
        );
        let (mut found, mut matched) = (Choice::from(0), 0u64);
        for counter in first..=last {
            let equal = self.compute(counter)?.expose().as_bytes().ct_eq(typed.as_bytes());
            matched = u64::conditional_select(&matched, &counter, equal);
            found |= equal;
        }
        Ok(bool::from(found).then_some(matched))
    }

    fn compute(&self, counter: u64) -> Result<SecretString> {
        code::compute(self.secret.expose(), self.algorithm, self.format, counter)
    }

    fn period(&self) -> Result<u32> {
        match self.kind {
            // `max(1)` : la période est validée à la construction, mais une division par
            // zéro ne doit pas dépendre d'un autre fichier.
            OtpKind::Totp { period } => Ok(period.max(1)),
            OtpKind::Hotp { .. } => Err(AuthError::NotTimeBased),
        }
    }

    fn counter(&self) -> Result<u64> {
        match self.kind {
            OtpKind::Hotp { counter } => Ok(counter),
            OtpKind::Totp { .. } => Err(AuthError::NotCounterBased),
        }
    }

    fn at_counter(&self, counter: u64) -> Self {
        Otp { kind: OtpKind::Hotp { counter }, ..self.clone() }
    }
}

/// Une clé en base32 saisie à la main.
fn typed_secret(text: &str) -> Result<SecretBytes> {
    let secret = base32::decode(text).ok_or(AuthError::Format)?;
    if secret.len() < MIN_TYPED_SECRET { Err(AuthError::InvalidSecret) } else { Ok(secret) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grouped;
    use proptest::prelude::*;

    const SEED: &[u8] = b"1234567890123456789012345678901234567890123456789012345678901234";

    fn at(seconds: u64) -> Millis {
        Millis(seconds * 1000)
    }

    fn totp(algorithm: Algorithm, digits: u8) -> Otp {
        let length = match algorithm {
            Algorithm::Sha1 => 20,
            Algorithm::Sha256 => 32,
            Algorithm::Sha512 => 64,
        };
        let (format, kind) = (CodeFormat::Decimal { digits }, OtpKind::Totp { period: 30 });
        Otp::new(SEED[..length].into(), algorithm, format, kind, "", "").unwrap()
    }

    fn hotp(counter: u64) -> Otp {
        let format = CodeFormat::Decimal { digits: 6 };
        Otp::new(SEED[..20].into(), Algorithm::Sha1, format, OtpKind::Hotp { counter }, "", "").unwrap()
    }

    /// RFC 6238, annexe B.
    #[test]
    fn vecteurs_rfc_6238() {
        for (time, sha1, sha256, sha512) in [
            (59, "94287082", "46119246", "90693936"),
            (1_111_111_109, "07081804", "68084774", "25091201"),
            (1_111_111_111, "14050471", "67062674", "99943326"),
            (1_234_567_890, "89005924", "91819424", "93441116"),
            (2_000_000_000, "69279037", "90698825", "38618901"),
            (20_000_000_000, "65353130", "77737706", "47863826"),
        ] {
            assert_eq!(totp(Algorithm::Sha1, 8).code_at(at(time)).unwrap().expose(), sha1, "{time}");
            assert_eq!(totp(Algorithm::Sha256, 8).code_at(at(time)).unwrap().expose(), sha256, "{time}");
            assert_eq!(totp(Algorithm::Sha512, 8).code_at(at(time)).unwrap().expose(), sha512, "{time}");
        }
    }

    /// RFC 4226, annexe D.
    #[test]
    fn vecteurs_rfc_4226() {
        let mut state = hotp(0);
        for (counter, expected) in [
            "755224", "287082", "359152", "969429", "338314", "254676", "287922", "162583", "399871",
            "520489",
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(state.kind(), OtpKind::Hotp { counter: counter as u64 });
            let (code, next) = state.next_hotp().unwrap();
            assert_eq!(code.expose(), expected);
            state = next;
        }
    }

    /// Vecteurs publiés par KeePassXC (`TestTotp`).
    #[test]
    fn vecteurs_steam() {
        let otp = Otp::parse("steam://63BEDWCQZKTQWPESARIERL5DTTQFCJTK").unwrap();
        assert_eq!(otp.code_at(at(1_511_200_518)).unwrap().expose(), "FR8RV");
        assert_eq!(otp.code_at(at(1_511_200_714)).unwrap().expose(), "9P3VP");
        assert_eq!(otp.verify_at("fr8rv", at(1_511_200_518), 0).unwrap(), Some(1_511_200_518 / 30));
        assert_eq!(Otp::parse(otp.uri().expose()).unwrap(), otp);
    }

    #[test]
    fn six_chiffres_et_decompte() {
        let otp = totp(Algorithm::Sha1, 6);
        assert_eq!(otp.code_at(at(59)).unwrap().expose(), "287082");
        assert_eq!(grouped(&otp.code_at(at(59)).unwrap()).expose(), "287 082");
        assert_eq!(otp.seconds_remaining(at(59)), Some(1));
        assert_eq!(otp.seconds_remaining(at(60)), Some(30));
        assert_ne!(otp.code_at(at(59)).unwrap(), otp.code_at(at(60)).unwrap());
    }

    #[test]
    fn compteur_epuise() {
        assert!(hotp(u64::MAX - 1).next_hotp().is_ok());
        assert_eq!(hotp(u64::MAX).next_hotp(), Err(AuthError::CounterExhausted));
        // La fenêtre s'arrête au dernier compteur au lieu de déborder.
        assert_eq!(hotp(u64::MAX).verify_counter("x", MAX_LOOK_AHEAD), Ok(None));
        assert!(totp(Algorithm::Sha1, 6).code_at(Millis(u64::MAX)).is_ok());
        assert!(totp(Algorithm::Sha1, 6).verify_at("", Millis(u64::MAX), MAX_WINDOW).unwrap().is_none());
    }

    #[test]
    fn heure_et_compteur_ne_se_melangent_pas() {
        assert_eq!(hotp(0).code_at(at(0)), Err(AuthError::NotTimeBased));
        assert_eq!(hotp(0).verify_at("755224", at(0), 1), Err(AuthError::NotTimeBased));
        assert_eq!(hotp(0).seconds_remaining(at(0)), None);
        let time = totp(Algorithm::Sha1, 6);
        assert_eq!(time.next_hotp(), Err(AuthError::NotCounterBased));
        assert_eq!(time.verify_counter("755224", 1), Err(AuthError::NotCounterBased));
    }

    #[test]
    fn verification_a_fenetre() {
        let otp = totp(Algorithm::Sha1, 6);
        let code = otp.code_at(at(1_000_000)).unwrap();
        let step = 1_000_000 / 30;
        for (now, window, expected) in [
            (1_000_000, 0, Some(step)),
            (1_000_030, 0, None),
            (1_000_030, 1, Some(step)),
            (999_970, 1, Some(step)),
            (1_000_060, 1, None),
        ] {
            assert_eq!(otp.verify_at(code.expose(), at(now), window).unwrap(), expected, "{now} {window}");
        }
        // Au tout début de l'époque, la fenêtre ne descend pas sous zéro.
        assert_eq!(otp.verify_at("755 224", at(0), 3).unwrap(), Some(0));
        assert_eq!(otp.verify_at("75522", at(0), 3).unwrap(), None);
        assert!(otp.verify_at("755224", at(0), MAX_WINDOW + 1).is_err());
    }

    #[test]
    fn verification_a_compteur() {
        let state = hotp(0);
        assert_eq!(state.verify_counter("338314", 3).unwrap(), None);
        let next = state.verify_counter("338314", 4).unwrap().unwrap();
        assert_eq!(next.kind(), OtpKind::Hotp { counter: 5 });
        // Le code reconnu ne ressert pas.
        assert_eq!(next.verify_counter("338314", 10).unwrap(), None);
        assert!(state.verify_counter("338314", MAX_LOOK_AHEAD + 1).is_err());
    }

    #[test]
    fn secret_nu() {
        let link = Otp::parse("otpauth://totp/moi@exemple.fr?secret=JBSWY3DPEHPK3PXP").unwrap();
        let bare = Otp::parse(" jbsw y3dp ehpk 3pxp\n").unwrap();
        assert_eq!(bare.secret(), link.secret());
        assert_eq!(bare.code_at(at(59)).unwrap(), link.code_at(at(59)).unwrap());
        assert_eq!(Otp::parse(""), Err(AuthError::InvalidSecret));
        assert_eq!(Otp::parse("bonjour"), Err(AuthError::InvalidSecret));
        assert_eq!(Otp::parse("pas du tout !"), Err(AuthError::Format));
        assert_eq!(Otp::parse(&"A".repeat(Limits::SECRET + 1)), Err(AuthError::TooLarge));
        assert_eq!(Otp::parse(&"A".repeat(Limits::SECRET)), Err(AuthError::TooLarge));
    }

    /// Un site qui n'affiche que « clé, SHA-256, 8 chiffres, 60 s ».
    #[test]
    fn cle_et_ses_parametres() {
        let (eight, minute) = (CodeFormat::Decimal { digits: 8 }, OtpKind::Totp { period: 60 });
        let key = "gezd gnbv gy3t qojq gezd gnbv gy3t qojq gezd gnbv gy3t qojq geza";
        let otp = Otp::from_key(key, Algorithm::Sha256, eight, minute, " Banque ", "ada@exemple.fr").unwrap();
        assert_eq!((otp.issuer(), otp.account()), ("Banque", "ada@exemple.fr"));
        // Le vecteur du RFC 6238 pour SHA-256 à 59 s : la même clé, la période d'à côté.
        assert_eq!(otp.code_at(at(119)).unwrap().expose(), "46119246");
        assert_eq!(Otp::parse(otp.uri().expose()).unwrap(), otp);

        let six = CodeFormat::Decimal { digits: 6 };
        let counter = OtpKind::Hotp { counter: 7 };
        let otp = Otp::from_key("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", Algorithm::Sha1, six, counter, "", "");
        let otp = Otp::parse(otp.unwrap().uri().expose()).unwrap();
        assert_eq!(otp.next_hotp().unwrap().0.expose(), "162583");

        let refused = |key: &str, format, kind| Otp::from_key(key, Algorithm::Sha1, format, kind, "", "");
        let link = "otpauth://totp/a?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ";
        assert_eq!(refused(link, six, minute), Err(AuthError::Format));
        assert_eq!(refused("bonjour", six, minute), Err(AuthError::InvalidSecret));
        assert_eq!(refused(&"A".repeat(Limits::SECRET + 1), six, minute), Err(AuthError::TooLarge));
        let nine = CodeFormat::Decimal { digits: 9 };
        assert!(matches!(refused(key, nine, minute), Err(AuthError::InvalidParameter(_))));
        let long = OtpKind::Totp { period: 301 };
        assert!(matches!(refused(key, six, long), Err(AuthError::InvalidParameter(_))));
    }

    #[test]
    fn parametres_refuses() {
        let make = |algorithm, format, kind| Otp::new(SEED.into(), algorithm, format, kind, "", "");
        let time = OtpKind::Totp { period: 30 };
        for digits in [0, 5, 9, 255] {
            assert!(make(Algorithm::Sha1, CodeFormat::Decimal { digits }, time).is_err());
        }
        let six = CodeFormat::Decimal { digits: 6 };
        for period in [0, 4, 301, u32::MAX] {
            assert!(make(Algorithm::Sha1, six, OtpKind::Totp { period }).is_err());
        }
        assert!(make(Algorithm::Sha256, CodeFormat::Steam, time).is_err());
        assert!(make(Algorithm::Sha1, CodeFormat::Steam, OtpKind::Hotp { counter: 0 }).is_err());
        assert!(Otp::new(SecretBytes::default(), Algorithm::Sha1, six, time, "", "").is_err());
    }

    #[test]
    fn entree_du_coffre() {
        let mut item =
            keyforge_testkit::login(keyforge_domain::Id::random(), "Banque", "moi", "x", "banque.fr");
        assert!(Otp::of_item(&item).is_none());
        let Payload::Login(login) = &mut item.payload else { panic!("type") };
        login.otp = Some("otpauth://totp/Banque:moi?secret=JBSWY3DPEHPK3PXP".into());
        assert_eq!(Otp::of_item(&item).unwrap().issuer(), "Banque");
        let uri = SecretString::from("n'importe quoi");
        item.payload = Payload::Otp(keyforge_domain::Otp { uri });
        assert!(Otp::of_item(&item).is_none());
    }

    #[test]
    fn debug_ne_montre_pas_le_secret() {
        let debug = format!("{:?}", Otp::parse("JBSWY3DPEHPK3PXP").unwrap());
        assert!(debug.contains("[secret]") && !debug.contains("72"), "{debug}");
    }

    proptest! {
        #[test]
        fn tout_code_est_reconnu(
            secret in proptest::collection::vec(any::<u8>(), 1..100),
            digits in 6u8..=8,
            period in 5u32..=300,
            seconds in 0u64..10_000_000_000,
        ) {
            let (format, kind) = (CodeFormat::Decimal { digits }, OtpKind::Totp { period });
            let otp = Otp::new(SecretBytes::new(secret), Algorithm::Sha256, format, kind, "", "").unwrap();
            let code = otp.code_at(at(seconds)).unwrap();
            prop_assert_eq!(code.len(), usize::from(digits));
            prop_assert!(otp.verify_at(code.expose(), at(seconds), 0).unwrap().is_some());
        }

        #[test]
        fn texte_quelconque_sans_panique(text in ".{0,200}") {
            let _ = Otp::parse(&text);
        }
    }
}
