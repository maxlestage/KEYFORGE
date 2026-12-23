//! Les fichiers d'autres apps : CSV et JSON, reconnus à leur contenu, puis CSV quelconque dont
//! les colonnes sont devinées.
#![no_main]

use keyforge_formats::{
    ColumnMap, FormatError, Import, Target, csv_headers, export_plaintext_csv, export_plaintext_json, import,
    import_csv_with,
};
use keyforge_fuzz::{NOW, VAULT};
use libfuzzer_sys::fuzz_target;

const TARGET: Target = Target { vault: VAULT, now: NOW };

fuzz_target!(|data: &[u8]| {
    match import(data, &TARGET) {
        Ok(import) => check(&import),
        Err(FormatError::Unrecognized) => {}
        Err(_) => return,
    }
    let Ok(headers) = csv_headers(data) else { return };
    let guess = ColumnMap::guess(&headers);
    let by_rank = ColumnMap { title: Some(0), password: Some(1), url: Some(2), ..ColumnMap::default() };
    for columns in [guess, by_rank] {
        if let Ok(import) = import_csv_with(data, &columns, &TARGET) {
            check(&import);
        }
    }
});

fn check(read: &Import) {
    assert_eq!(read.items.len() + read.report.ignored.len(), read.report.read);
    for item in &read.items {
        item.validate().unwrap();
    }
    if read.items.is_empty() {
        return;
    }
    let json = export_plaintext_json(&read.vaults, &read.items, NOW).unwrap();
    let again = import(json.expose().as_bytes(), &TARGET).unwrap();
    assert_eq!(again.items, read.items);
    // Un CSV perd le type des entrées, pas les entrées.
    let csv = export_plaintext_csv(&read.items);
    let again = import(csv.text.expose().as_bytes(), &TARGET).unwrap();
    assert_eq!(again.report.read, read.items.len());
}
