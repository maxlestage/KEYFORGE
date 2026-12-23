//! Un encodeur CBOR minimal (RFC 8949), dans la forme canonique qu'exige CTAP2 : entiers et
//! longueurs au plus court, longueurs définies, clés triées par type, puis longueur, puis
//! octets. Juste ce que WebAuthn demande à un fournisseur de passkeys ; aucune lecture.

/// Une valeur à encoder.
pub(crate) enum Value {
    /// Un entier.
    Int(i64),
    /// Des octets.
    Bytes(Vec<u8>),
    /// Un texte.
    Text(&'static str),
    /// Un dictionnaire, dans n'importe quel ordre. Les clés sont écrites par ce code, jamais
    /// lues d'une entrée : elles sont distinctes par construction.
    Map(Vec<(Value, Value)>),
}

impl Value {
    /// Les octets canoniques.
    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.write(&mut out);
        out
    }

    fn write(&self, out: &mut Vec<u8>) {
        match self {
            // Un négatif `n` s'écrit `-1 - n`, soit son complément à un.
            Value::Int(n) if *n < 0 => head(1, !n as u64, out),
            Value::Int(n) => head(0, *n as u64, out),
            Value::Bytes(bytes) => {
                head(2, bytes.len() as u64, out);
                out.extend_from_slice(bytes);
            }
            Value::Text(text) => {
                head(3, text.len() as u64, out);
                out.extend_from_slice(text.as_bytes());
            }
            Value::Map(entries) => {
                let mut entries: Vec<_> = entries.iter().map(|(k, v)| (k.encode(), v)).collect();
                let major = |key: &[u8]| key.first().map(|b| b >> 5);
                entries.sort_by(|(a, _), (b, _)| (major(a), a.len(), a).cmp(&(major(b), b.len(), b)));
                head(5, entries.len() as u64, out);
                for (key, value) in entries {
                    out.extend_from_slice(&key);
                    value.write(out);
                }
            }
        }
    }
}

/// L'octet de type et l'argument, au plus court.
fn head(major: u8, argument: u64, out: &mut Vec<u8>) {
    let major = major << 5;
    let bytes = argument.to_be_bytes();
    let [.., b4, b5, b6, b7] = bytes;
    match argument {
        0..=23 => out.push(major | b7),
        24..=0xFF => out.extend([major | 24, b7]),
        0x100..=0xFFFF => out.extend([major | 25, b6, b7]),
        0x1_0000..=0xFFFF_FFFF => out.extend([major | 26, b4, b5, b6, b7]),
        _ => {
            out.push(major | 27);
            out.extend(bytes);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use keyforge_crypto::hex;

    /// Les exemples de la RFC 8949, annexe A, pour les types que l'encodeur connaît.
    #[test]
    fn exemples_de_la_rfc_8949() {
        for (value, expected) in [
            (0, "00"),
            (1, "01"),
            (10, "0a"),
            (23, "17"),
            (24, "1818"),
            (25, "1819"),
            (100, "1864"),
            (1000, "1903e8"),
            (1_000_000, "1a000f4240"),
            (1_000_000_000_000, "1b000000e8d4a51000"),
            (-1, "20"),
            (-10, "29"),
            (-100, "3863"),
            (-1000, "3903e7"),
            (i64::MIN, "3b7fffffffffffffff"),
        ] {
            assert_eq!(hex(&Value::Int(value).encode()), expected);
        }
        assert_eq!(hex(&Value::Bytes(vec![]).encode()), "40");
        assert_eq!(hex(&Value::Bytes(vec![1, 2, 3, 4]).encode()), "4401020304");
        assert_eq!(hex(&Value::Text("IETF").encode()), "6449455446");
        assert_eq!(hex(&Value::Text("\u{6c34}").encode()), "63e6b0b4");
        assert_eq!(hex(&Value::Map(vec![]).encode()), "a0");
        let map = Value::Map(vec![(Value::Int(3), Value::Int(4)), (Value::Int(1), Value::Int(2))]);
        assert_eq!(hex(&map.encode()), "a201020304");
    }

    #[test]
    fn ordre_canonique_de_ctap2() {
        let key = |k| (k, Value::Int(0));
        let map = Value::Map(vec![
            key(Value::Text("bb")),
            key(Value::Text("aaa")),
            key(Value::Text("ab")),
            key(Value::Int(-3)),
            key(Value::Int(300)),
            key(Value::Int(-1)),
            key(Value::Int(3)),
        ]);
        // Type d'abord (3, 300, -1, -3), puis longueur (« ab », « bb », « aaa »), puis octets.
        assert_eq!(
            hex(&map.encode()),
            "a70300".to_owned() + "19012c00" + "2000" + "2200" + "62616200" + "62626200" + "6361616100"
        );
    }

    #[test]
    fn longueurs_au_plus_court() {
        assert_eq!(Value::Bytes(vec![0; 23]).encode()[..1], [0x57]);
        assert_eq!(Value::Bytes(vec![0; 24]).encode()[..2], [0x58, 24]);
        assert_eq!(Value::Bytes(vec![0; 256]).encode()[..3], [0x59, 1, 0]);
        assert_eq!(Value::Bytes(vec![0; 65_536]).encode()[..5], [0x5a, 0, 1, 0, 0]);
    }
}
