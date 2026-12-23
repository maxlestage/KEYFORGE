//! La lecture d'un CSV, ligne par ligne, dans une mémoire effacée à la fin.

use crate::{FormatError, ImportLimits, Result};
use csv_core::{ReadRecordResult, ReaderBuilder};
use zeroize::Zeroizing;

/// Les séparateurs essayés, dans l'ordre. Un tableur français écrit des points-virgules.
pub(super) const DELIMITERS: [u8; 3] = *b",;\t";

/// Un CSV en cours de lecture.
pub(super) struct Reader<'a> {
    parser: csv_core::Reader,
    input: &'a [u8],
    /// Les cellules de la ligne courante, bout à bout. Une ligne n'est jamais plus longue
    /// que le fichier : ce tampon n'est jamais agrandi, donc jamais recopié.
    cells: Zeroizing<Vec<u8>>,
    ends: Vec<usize>,
}

/// Les cellules d'une ligne.
pub(super) struct Row<'a> {
    cells: &'a str,
    ends: &'a [usize],
}

impl<'a> Reader<'a> {
    pub(super) fn new(text: &'a str, delimiter: u8) -> Self {
        Reader {
            parser: ReaderBuilder::new().delimiter(delimiter).build(),
            input: text.as_bytes(),
            cells: Zeroizing::new(vec![0; text.len() + 1]),
            ends: vec![0; ImportLimits::COLUMNS + 1],
        }
    }

    /// La ligne suivante. Les lignes vides sont sautées.
    pub(super) fn next(&mut self) -> Result<Option<Row<'_>>> {
        let (mut written, mut count) = (0, 0);
        loop {
            let (Some(output), Some(ends)) = (self.cells.get_mut(written..), self.ends.get_mut(count..))
            else {
                return Err(FormatError::Malformed("CSV"));
            };
            let (result, read, wrote, ended) = self.parser.read_record(self.input, output, ends);
            self.input = self.input.get(read..).unwrap_or_default();
            written += wrote;
            count += ended;
            match result {
                // Un second passage, avec une entrée vide, dit au lecteur que c'est la fin.
                ReadRecordResult::InputEmpty => {}
                ReadRecordResult::OutputFull => return Err(FormatError::Malformed("CSV")),
                ReadRecordResult::OutputEndsFull => return Err(FormatError::TooManyColumns),
                ReadRecordResult::Record => break,
                ReadRecordResult::End => return Ok(None),
            }
        }
        if count > ImportLimits::COLUMNS {
            return Err(FormatError::TooManyColumns);
        }
        let cells = self.cells.get(..written).and_then(|bytes| core::str::from_utf8(bytes).ok());
        let (Some(cells), Some(ends)) = (cells, self.ends.get(..count)) else {
            return Err(FormatError::Malformed("CSV"));
        };
        Ok(Some(Row { cells, ends }))
    }
}

impl<'a> Row<'a> {
    pub(super) fn len(&self) -> usize {
        self.ends.len()
    }

    /// La cellule de la colonne `index`, vide si la ligne est plus courte.
    pub(super) fn get(&self, index: usize) -> &'a str {
        let start = match index.checked_sub(1) {
            Some(previous) => self.ends.get(previous),
            None => Some(&0),
        };
        match (start, self.ends.get(index)) {
            (Some(&start), Some(&end)) => self.cells.get(start..end).unwrap_or(""),
            _ => "",
        }
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = &'a str> + '_ {
        (0..self.len()).map(|index| self.get(index))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn rows(text: &str, delimiter: u8) -> Vec<Vec<String>> {
        let mut reader = Reader::new(text, delimiter);
        let mut out = Vec::new();
        while let Some(row) = reader.next().unwrap() {
            out.push(row.iter().map(str::to_owned).collect());
        }
        out
    }

    #[test]
    fn guillemets_lignes_et_fins() {
        assert_eq!(
            rows("a,\"b \"\"x\"\"\n2\",\r\n\n;é,\"\",z", b','),
            [vec!["a", "b \"x\"\n2", ""], vec![";é", "", "z"]]
        );
        assert_eq!(rows("a;b\n", b';'), [["a", "b"]]);
        assert_eq!(rows("\"jamais fermé, fin", b','), [["jamais fermé, fin"]]);
        assert!(rows("", b',').is_empty());
    }

    #[test]
    fn colonnes_bornees() {
        let line = |n: usize| ",".repeat(n - 1);
        assert_eq!(rows(&line(ImportLimits::COLUMNS), b',')[0].len(), ImportLimits::COLUMNS);
        for n in [ImportLimits::COLUMNS + 1, ImportLimits::COLUMNS + 2, 10_000] {
            let text = line(n);
            let mut reader = Reader::new(&text, b',');
            assert_eq!(reader.next().err(), Some(FormatError::TooManyColumns), "{n}");
        }
    }

    proptest! {
        /// Le même résultat que la crate `csv`, sur n'importe quel texte.
        #[test]
        fn comme_la_crate_csv(text in "[a,\"é;\r\n ]{0,60}") {
            let mut reference = csv::ReaderBuilder::new().has_headers(false).flexible(true)
                .from_reader(text.as_bytes());
            let expected: Vec<Vec<String>> = reference.records()
                .map(|r| r.unwrap().iter().map(str::to_owned).collect()).collect();
            prop_assert_eq!(rows(&text, b','), expected);
        }
    }
}
