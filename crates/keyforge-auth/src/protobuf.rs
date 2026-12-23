//! Un lecteur protobuf minimal, borné par les octets qu'on lui donne : il n'alloue rien et
//! avance d'au moins un octet par champ. Il ne connaît pas les groupes, abandonnés depuis
//! longtemps par le format.

use crate::{AuthError, Result};

/// La valeur d'un champ.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Value<'a> {
    /// Un entier (`int32`, `int64`, énumération).
    Varint(u64),
    /// Des octets (`bytes`, `string`, message imbriqué).
    Bytes(&'a [u8]),
    /// Un champ de taille fixe, dont rien ne se sert ici.
    Fixed,
}

impl<'a> Value<'a> {
    pub(crate) fn varint(self) -> Result<u64> {
        if let Value::Varint(value) = self { Ok(value) } else { Err(AuthError::Migration) }
    }

    pub(crate) fn bytes(self) -> Result<&'a [u8]> {
        if let Value::Bytes(bytes) = self { Ok(bytes) } else { Err(AuthError::Migration) }
    }

    pub(crate) fn text(self) -> Result<&'a str> {
        core::str::from_utf8(self.bytes()?).map_err(|_| AuthError::Migration)
    }
}

/// Les champs d'un message, dans l'ordre.
pub(crate) struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    pub(crate) fn new(message: &'a [u8]) -> Self {
        Fields(message)
    }

    /// Le champ suivant : son numéro et sa valeur. `None` à la fin du message.
    pub(crate) fn next(&mut self) -> Result<Option<(u64, Value<'a>)>> {
        if self.0.is_empty() {
            return Ok(None);
        }
        let key = self.varint()?;
        let value = match key & 7 {
            0 => Value::Varint(self.varint()?),
            1 => self.take(8).map(|_| Value::Fixed)?,
            2 => {
                let length = usize::try_from(self.varint()?).map_err(|_| AuthError::Migration)?;
                Value::Bytes(self.take(length)?)
            }
            5 => self.take(4).map(|_| Value::Fixed)?,
            _ => return Err(AuthError::Migration),
        };
        // Le numéro 0 est interdit par le format.
        if key >> 3 == 0 { Err(AuthError::Migration) } else { Ok(Some((key >> 3, value))) }
    }

    fn take(&mut self, length: usize) -> Result<&'a [u8]> {
        let (head, tail) = self.0.split_at_checked(length).ok_or(AuthError::Migration)?;
        self.0 = tail;
        Ok(head)
    }

    /// Un entier en base 128 : dix octets au plus, 64 bits au plus.
    fn varint(&mut self) -> Result<u64> {
        let mut value = 0u64;
        for shift in (0..64).step_by(7) {
            let (&byte, tail) = self.0.split_first().ok_or(AuthError::Migration)?;
            self.0 = tail;
            let bits = u64::from(byte & 0x7f);
            // Le dixième octet n'a plus qu'un bit à donner.
            if shift == 63 && bits > 1 {
                return Err(AuthError::Migration);
            }
            value |= bits << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(AuthError::Migration)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn exemples_de_la_documentation() {
        // Documentation de protobuf : 150 dans le champ 1, « testing » dans le champ 2.
        let mut fields = Fields::new(b"\x08\x96\x01\x12\x07testing");
        assert_eq!(fields.next(), Ok(Some((1, Value::Varint(150)))));
        assert_eq!(fields.next(), Ok(Some((2, Value::Bytes(b"testing")))));
        assert_eq!(fields.next(), Ok(None));
    }

    #[test]
    fn entiers_extremes() {
        let max = [&[0x08][..], &[0xff; 9], &[0x01]].concat();
        assert_eq!(Fields::new(&max).next(), Ok(Some((1, Value::Varint(u64::MAX)))));
        let overflow = [&[0x08][..], &[0xff; 9], &[0x02]].concat();
        assert!(Fields::new(&overflow).next().is_err());
        let endless = [&[0x08][..], &[0x80; 20]].concat();
        assert!(Fields::new(&endless).next().is_err());
    }

    #[test]
    fn messages_refuses() {
        for bad in [
            &b"\x08"[..],                                    // valeur absente
            b"\x12\x05abc",                                  // longueur trop grande
            b"\x12\xff\xff\xff\xff\xff\xff\xff\xff\xff\x01", // longueur démesurée
            b"\x00\x00",                                     // champ numéro 0
            b"\x0b",                                         // groupe
            b"\x0d\x00\x00",                                 // fixe tronqué
        ] {
            assert!(Fields::new(bad).next().is_err(), "{bad:?}");
        }
        assert_eq!(Fields::new(b"\x0d1234").next(), Ok(Some((1, Value::Fixed))));
        assert_eq!(Fields::new(b"\x0912345678").next(), Ok(Some((1, Value::Fixed))));
    }

    proptest! {
        #[test]
        fn octets_quelconques(data in proptest::collection::vec(any::<u8>(), 0..300)) {
            let mut fields = Fields::new(&data);
            let mut count = 0;
            while let Ok(Some(_)) = fields.next() {
                count += 1;
            }
            prop_assert!(count <= data.len());
        }
    }
}
