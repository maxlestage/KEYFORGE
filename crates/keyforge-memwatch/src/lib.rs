//! Un allocateur témoin, pour les tests : il regarde chaque zone **au moment où elle est rendue** au
//! système, et compte celles qui ne sont pas entièrement à zéro.
//!
//! Posé sous l'allocateur du pont, qui doit tout effacer, il prouve que rien ne lui échappe : ni un
//! texte lâché sans précaution, ni l'ancien tampon d'une chaîne qui a grandi. Il ne dit rien de la
//! pile, des registres, ni d'une zone encore en service.
//!
//! Ne fait jamais partie de l'application.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicU64, Ordering};

static FREED: AtomicU64 = AtomicU64::new(0);
static DIRTY: AtomicU64 = AtomicU64::new(0);

/// L'allocateur du système, observé.
#[derive(Clone, Copy, Debug, Default)]
pub struct Watcher;

/// Ce que le témoin a vu depuis le lancement, dans tout le processus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    /// Les zones rendues.
    pub freed: u64,
    /// Celles qui contenaient encore quelque chose.
    pub dirty: u64,
}

/// Le compte en ce moment.
pub fn seen() -> Seen {
    Seen { freed: FREED.load(Ordering::SeqCst), dirty: DIRTY.load(Ordering::SeqCst) }
}

/// Vrai si un octet n'est pas nul. Par blocs, sans sortir au premier : des centaines de Mio passent
/// par ici dans les tests du pont.
fn has_content(zone: &[u8]) -> bool {
    zone.chunks(4096).any(|block| block.iter().fold(0, |all, byte| all | byte) != 0)
}

// `realloc` n'est pas écrit : celui du trait prend une zone neuve, copie, et rend l'ancienne par
// `dealloc`. Un allocateur posé au-dessus qui agrandirait sur place sans effacer serait donc vu.
//
// SAFETY: chaque appel va au système avec les arguments reçus ; compter ne touche pas à la zone.
unsafe impl GlobalAlloc for Watcher {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // À zéro, pour que `dealloc` ne lise jamais un octet que personne n'a écrit.
        //
        // SAFETY: les obligations de l'appelant sont celles du système.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: l'appelant rend une zone de cette taille, à lui seul jusqu'à la ligne suivante, et
        // initialisée par `alloc`.
        let zone = unsafe { std::slice::from_raw_parts(ptr, layout.size()) };
        FREED.fetch_add(1, Ordering::SeqCst);
        if has_content(zone) {
            DIRTY.fetch_add(1, Ordering::SeqCst);
        }
        // SAFETY: la zone vient de `alloc`, donc du système, avec la même description.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Prend une zone, y écrit `content` au rang `at`, la rend ; dit ce que le témoin a vu.
    fn free(size: usize, at: usize, content: u8) -> Seen {
        let layout = Layout::from_size_align(size, 8).unwrap();
        let before = seen();
        // SAFETY: `size` n'est pas nul, `at` est dans la zone, qui est rendue une seule fois.
        unsafe {
            let zone = Watcher.alloc(layout);
            assert!(!zone.is_null() && at < size);
            zone.add(at).write(content);
            Watcher.dealloc(zone, layout);
        }
        let after = seen();
        Seen { freed: after.freed - before.freed, dirty: after.dirty - before.dirty }
    }

    /// Un seul test : les compteurs sont ceux du processus. Le témoin n'y est pas l'allocateur global.
    #[test]
    fn un_seul_octet_oublie_se_voit() {
        for size in [1, 7, 4096, 4097, 100_000] {
            for at in [0, size / 2, size - 1] {
                assert_eq!(free(size, at, 0), Seen { freed: 1, dirty: 0 }, "{size} {at}");
                assert_eq!(free(size, at, 1), Seen { freed: 1, dirty: 1 }, "{size} {at}");
            }
        }

        // Agrandir rend l'ancienne zone.
        let (old, before) = (Layout::from_size_align(16, 1).unwrap(), seen());
        // SAFETY: la zone est écrite dans ses bornes, agrandie, puis rendue avec sa nouvelle taille.
        unsafe {
            let zone = Watcher.alloc(old);
            assert!(!zone.is_null());
            zone.write_bytes(7, 16);
            let grown = Watcher.realloc(zone, old, 64);
            assert!(!grown.is_null());
            grown.write_bytes(0, 64);
            Watcher.dealloc(grown, Layout::from_size_align(64, 1).unwrap());
        }
        let after = seen();
        assert_eq!((after.freed - before.freed, after.dirty - before.dirty), (2, 1));
    }
}
