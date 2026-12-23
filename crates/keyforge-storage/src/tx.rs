use crate::fuse::Fuse;
use crate::{MAX_VALUE, Result, StorageError, Table};
use redb::{ReadTransaction, ReadableTable, ReadableTableMetadata, WriteTransaction};

type Bytes = &'static [u8];

/// Une vue figée de la base ([`crate::Store::read`]).
pub struct ReadTx<'a> {
    pub(crate) txn: ReadTransaction,
    pub(crate) fuse: &'a Fuse,
}

/// Des écritures en cours ([`crate::Store::write`]). Rien n'est visible, ni sur le disque ni
/// pour les lectures, avant la validation.
pub struct WriteTx<'a> {
    pub(crate) txn: WriteTransaction,
    pub(crate) fuse: &'a Fuse,
    /// Une opération a échoué : la transaction ne sera pas validée, même si l'appelant a
    /// ignoré l'erreur. Une écriture à moitié faite serait une perte silencieuse.
    pub(crate) failed: bool,
}

impl ReadTx<'_> {
    /// La valeur d'une clé.
    pub fn get(&self, table: Table, key: &[u8]) -> Result<Option<Vec<u8>>> {
        table.check_key(key)?;
        get(self.fuse, &self.fuse.run(|| self.txn.open_table(table.definition()))?, key)
    }

    /// Le nombre de valeurs d'une table.
    pub fn len(&self, table: Table) -> Result<u64> {
        self.fuse.run(|| self.txn.open_table(table.definition())?.len().map_err(redb::TableError::from))
    }

    /// Parcourt une table dans l'ordre des clés. Une erreur de `visit` arrête le parcours.
    pub fn iter<E: From<StorageError>>(
        &self,
        table: Table,
        visit: impl FnMut(&[u8], &[u8]) -> core::result::Result<(), E>,
    ) -> core::result::Result<(), E> {
        iter(self.fuse, &self.fuse.run(|| self.txn.open_table(table.definition()))?, visit)
    }
}

impl WriteTx<'_> {
    /// La valeur d'une clé, écritures de cette transaction comprises.
    pub fn get(&mut self, table: Table, key: &[u8]) -> Result<Option<Vec<u8>>> {
        table.check_key(key)?;
        let result = self
            .fuse
            .run(|| self.txn.open_table(table.definition()))
            .and_then(|opened| get(self.fuse, &opened, key));
        self.note(result)
    }

    /// Parcourt une table dans l'ordre des clés, écritures de cette transaction comprises.
    pub fn iter<E: From<StorageError>>(
        &mut self,
        table: Table,
        visit: impl FnMut(&[u8], &[u8]) -> core::result::Result<(), E>,
    ) -> core::result::Result<(), E> {
        let opened = self.fuse.run(|| self.txn.open_table(table.definition()));
        match opened {
            Ok(opened) => iter(self.fuse, &opened, visit),
            Err(error) => {
                self.failed = true;
                Err(error.into())
            }
        }
    }

    /// Écrit une valeur, à la place de l'ancienne s'il y en a une.
    pub fn put(&mut self, table: Table, key: &[u8], value: &[u8]) -> Result<()> {
        let result = table.check_key(key).and_then(|()| {
            if value.len() > MAX_VALUE {
                return Err(StorageError::TooLarge);
            }
            self.fuse.run(|| {
                let mut opened = self.txn.open_table(table.definition())?;
                opened.insert(key, value).map(|_| ()).map_err(redb::TableError::from)
            })
        });
        self.note(result)
    }

    /// Retire une valeur. Rend faux si elle n'existait pas.
    pub fn delete(&mut self, table: Table, key: &[u8]) -> Result<bool> {
        let result = table.check_key(key).and_then(|()| {
            self.fuse.run(|| {
                let mut opened = self.txn.open_table(table.definition())?;
                opened.remove(key).map(|old| old.is_some()).map_err(redb::TableError::from)
            })
        });
        self.note(result)
    }

    fn note<T>(&mut self, result: Result<T>) -> Result<T> {
        self.failed |= result.is_err();
        result
    }
}

fn get(fuse: &Fuse, table: &impl ReadableTable<Bytes, Bytes>, key: &[u8]) -> Result<Option<Vec<u8>>> {
    fuse.run(|| Ok::<_, redb::StorageError>(table.get(key)?.map(|value| value.value().to_vec())))
}

fn iter<E: From<StorageError>>(
    fuse: &Fuse,
    table: &impl ReadableTable<Bytes, Bytes>,
    mut visit: impl FnMut(&[u8], &[u8]) -> core::result::Result<(), E>,
) -> core::result::Result<(), E> {
    let mut entries = fuse.run(|| table.iter())?;
    // `visit` est appelé hors de l'isolation : une panique de l'appelant est la sienne.
    while let Some((key, value)) = fuse.run(|| entries.next().transpose())? {
        visit(key.value(), value.value())?;
    }
    Ok(())
}
