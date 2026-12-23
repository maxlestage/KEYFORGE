//! Un support qui tombe en panne sur commande. Partagé avec les tests de `keyforge-vault`.
#![allow(dead_code, missing_docs)]

use keyforge_storage::{BackendError, StorageBackend};
use std::io;
use std::sync::{Arc, Mutex, MutexGuard};

/// Ce qui arrive quand le nombre d'écritures permises est épuisé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// L'écriture est refusée, comme sur un disque plein.
    DiskFull,
    /// La moitié des octets passent, puis plus rien : une coupure au milieu d'une page.
    Torn,
}

#[derive(Debug)]
struct Disk {
    /// Ce que le processus voit.
    current: Vec<u8>,
    /// Ce qui survivrait à une coupure : l'état à la dernière synchronisation.
    synced: Vec<u8>,
    /// Les opérations d'écriture encore permises.
    budget: Option<usize>,
    /// La panne ne touche qu'une opération.
    transient: bool,
    fault: Fault,
    operations: usize,
}

/// Un disque en mémoire, partagé entre le support et le test.
#[derive(Clone, Debug)]
pub struct FaultyDisk(Arc<Mutex<Disk>>);

impl FaultyDisk {
    pub fn new(content: Vec<u8>) -> Self {
        FaultyDisk(Arc::new(Mutex::new(Disk {
            current: content.clone(),
            synced: content,
            budget: None,
            transient: false,
            fault: Fault::DiskFull,
            operations: 0,
        })))
    }

    fn lock(&self) -> MutexGuard<'_, Disk> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Tombe en panne après `operations` écritures ou synchronisations.
    pub fn fail_after(&self, operations: usize, fault: Fault) {
        let mut disk = self.lock();
        disk.budget = Some(operations);
        disk.fault = fault;
        disk.operations = 0;
    }

    /// La prochaine panne ne touchera qu'une opération, puis le disque remarchera.
    pub fn heal_on_failure(&self) {
        self.lock().transient = true;
    }

    /// Répare le disque ; rend le nombre d'opérations faites depuis [`Self::fail_after`].
    pub fn heal(&self) -> usize {
        let mut disk = self.lock();
        disk.budget = None;
        disk.operations
    }

    pub fn current(&self) -> Vec<u8> {
        self.lock().current.clone()
    }

    pub fn synced(&self) -> Vec<u8> {
        self.lock().synced.clone()
    }

    /// Vrai si l'opération est permise.
    fn spend(disk: &mut Disk) -> bool {
        disk.operations += 1;
        match &mut disk.budget {
            None => true,
            Some(0) => {
                if disk.transient {
                    disk.budget = None;
                }
                false
            }
            Some(left) => {
                *left -= 1;
                true
            }
        }
    }
}

fn full() -> BackendError {
    BackendError::Io(io::ErrorKind::StorageFull.into())
}

impl StorageBackend for FaultyDisk {
    fn len(&self) -> Result<u64, BackendError> {
        Ok(self.lock().current.len() as u64)
    }

    fn read(&self, offset: u64, out: &mut [u8]) -> Result<(), BackendError> {
        let disk = self.lock();
        let start = offset as usize;
        let source = disk
            .current
            .get(start..start + out.len())
            .ok_or(BackendError::Io(io::ErrorKind::UnexpectedEof.into()))?;
        out.copy_from_slice(source);
        Ok(())
    }

    fn set_len(&self, len: u64) -> Result<(), BackendError> {
        let mut disk = self.lock();
        if !Self::spend(&mut disk) {
            return Err(full());
        }
        disk.current.resize(len as usize, 0);
        Ok(())
    }

    fn sync_data(&self) -> Result<(), BackendError> {
        let mut disk = self.lock();
        if !Self::spend(&mut disk) {
            return Err(full());
        }
        disk.synced = disk.current.clone();
        Ok(())
    }

    fn write(&self, offset: u64, data: &[u8]) -> Result<(), BackendError> {
        let mut disk = self.lock();
        let allowed = Self::spend(&mut disk);
        let length = match (allowed, disk.fault) {
            (true, _) => data.len(),
            (false, Fault::Torn) => data.len() / 2,
            (false, Fault::DiskFull) => 0,
        };
        let start = offset as usize;
        disk.current[start..start + length].copy_from_slice(&data[..length]);
        if allowed { Ok(()) } else { Err(full()) }
    }
}
