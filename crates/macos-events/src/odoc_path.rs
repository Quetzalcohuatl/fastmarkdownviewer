//! Recover the exact path components when Foundation cannot resolve a bookmark.

use std::path::PathBuf;

// Apple does not document this record layout. The fallback uses the component
// records observed in Ventura bookmarks and bounds the scan of unfamiliar data.
pub(crate) const MAX_BOOKMARK_BYTES: usize = 256 * 1024;
const MAX_COMPONENTS: usize = 128;
const MAX_COMPONENT_BYTES: usize = 1024;
const MAX_CANDIDATES: usize = 16;

pub(crate) fn bookmark_chain(data: &[u8]) -> Option<PathBuf> {
    if !data.starts_with(b"book") || data.len() > MAX_BOOKMARK_BYTES {
        return None;
    }

    let mut scan = 4;
    let mut checked = 0;
    let mut candidate = None;
    while scan < data.len() {
        let Some((first, mut end)) = component_at(data, scan) else {
            scan += 1;
            continue;
        };
        let mut components = vec![first];
        while let Some((component, next_end)) = next_component(data, end) {
            if components.len() == MAX_COMPONENTS {
                return None;
            }
            components.push(component);
            end = next_end;
        }
        scan = end;
        if let Some(path) = absolute_path(&components) {
            checked += 1;
            if checked > MAX_CANDIDATES {
                return None;
            }
            if path.is_file() {
                if candidate.as_ref().is_some_and(|previous| *previous != path) {
                    return None;
                }
                candidate = Some(path);
            }
        }
    }
    candidate
}

/// The length and type are little-endian. Records contain raw UTF-8 names and
/// can be followed by up to three zero padding bytes.
fn component_at(data: &[u8], offset: usize) -> Option<(&[u8], usize)> {
    let header = data.get(offset..offset + 8)?;
    let length = u32::from_le_bytes(header[..4].try_into().ok()?) as usize;
    if header[4..] != [1, 1, 0, 0] || !(1..=MAX_COMPONENT_BYTES).contains(&length) {
        return None;
    }
    let end = offset + 8 + length;
    Some((data.get(offset + 8..end)?, end))
}

fn next_component(data: &[u8], end: usize) -> Option<(&[u8], usize)> {
    for padding in 0..=3 {
        let offset = end + padding;
        if let Some(record) = component_at(data, offset) {
            return Some(record);
        }
        if data.get(offset) != Some(&0) {
            break;
        }
    }
    None
}

fn absolute_path(components: &[&[u8]]) -> Option<PathBuf> {
    if components.len() < 2 {
        return None;
    }
    let mut path = PathBuf::from("/");
    for bytes in components {
        let name = std::str::from_utf8(bytes).ok()?;
        if name.is_empty() || matches!(name, "." | "..") || name.contains(['/', '\0']) {
            return None;
        }
        path.push(name);
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::bookmark_chain;

    /// Append a bookmark-style record: `[length u32 LE][magic u16 LE + 00 00][bytes]`,
    /// NUL-padded to a 4-byte boundary, as the Ventura captures pack them.
    fn push_record(data: &mut Vec<u8>, magic: u16, bytes: &[u8]) {
        data.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        data.extend_from_slice(&magic.to_le_bytes());
        data.extend_from_slice(&[0, 0]);
        data.extend_from_slice(bytes);
        while !data.len().is_multiple_of(4) {
            data.push(0);
        }
    }

    /// A bookmark-style blob whose 0x0101 component records spell `names` in their
    /// exact bytes, preceded by a `book` header and followed by an NFD-normalized
    /// 0x0105 full-path record, as the captures carried both encodings.
    fn blob(names: &[&str], full_path: &str) -> Vec<u8> {
        let mut data = b"book\x00\x00\x00\x00".to_vec();
        for name in names {
            push_record(&mut data, 0x0101, name.as_bytes());
        }
        push_record(&mut data, 0x0105, full_path.as_bytes());
        data
    }

    /// The path components of `path` (its bytes are all valid UTF-8 in these tests).
    /// Splits on '/', which is why it and the four file-backed tests are Unix-only:
    /// a Windows temp path has no '/' and would yield one unjoinable component.
    #[cfg(unix)]
    fn components_of(path: &std::path::Path) -> Vec<&str> {
        path.to_str()
            .expect("test paths are UTF-8")
            .trim_start_matches('/')
            .split('/')
            .collect()
    }

    /// A chain of byte-exact 0x0101 records delivers the on-disk NFC bytes even
    /// though the blob also carries the NFD-normalized full-path record — the exact
    /// shape of the Ventura failure.
    #[cfg(unix)]
    #[test]
    fn bookmark_chain_delivers_the_on_disk_nfc_bytes_beside_an_nfd_full_path() {
        let directory = std::env::temp_dir().join(format!("fmv-bmrk-{}", std::process::id()));
        let nfc = directory.join("\u{00c1}rea fiscal"); // NFC: UTF-8 c3 81
        std::fs::create_dir_all(&nfc).expect("create the NFC-named directory");
        let file = nfc.join("doc.pdf");
        std::fs::write(&file, b"%PDF-1.4\n").expect("create the file");
        let names = components_of(&file);
        let nfd_full_path = file
            .to_str()
            .expect("UTF-8")
            .replace('\u{00c1}', "A\u{0301}");
        let data = blob(&names, &nfd_full_path);

        let delivered = bookmark_chain(&data).expect("the chain names an existing file");

        assert_eq!(delivered, file);
        assert!(
            delivered
                .as_os_str()
                .as_encoded_bytes()
                .windows(2)
                .any(|pair| pair == [0xc3, 0x81]),
            "the delivered path keeps the NFC bytes, not the NFD full path"
        );
        std::fs::remove_dir_all(&directory).expect("clean up");
    }

    /// Existence gating: a well-formed chain that names no file is not delivered.
    #[test]
    fn bookmark_chain_rejects_a_chain_that_names_no_file() {
        let data = blob(
            &["definitely", "missing", "nowhere.pdf"],
            "/definitely/missing/nowhere.pdf",
        );
        assert_eq!(bookmark_chain(&data), None);
    }

    /// A single record is not a path, whatever it names.
    #[test]
    fn bookmark_chain_needs_two_components() {
        let mut single = b"book\x00\x00\x00\x00".to_vec();
        push_record(&mut single, 0x0101, b"doc.pdf");
        assert_eq!(bookmark_chain(&single), None);
    }

    /// Malformed and adversarial blobs are rejected without panicking.
    #[test]
    fn malformed_bookmarks_are_rejected_without_panicking() {
        assert_eq!(bookmark_chain(&[]), None);
        assert_eq!(bookmark_chain(b"book"), None);
        // A header that stops mid-way.
        assert_eq!(bookmark_chain(&[0, 0, 0, 4, 0x01, 0x01]), None);
        // A length that runs past the data.
        assert_eq!(bookmark_chain(&[4, 0, 0, 0, 0x01, 0x01, 0, 0, b'a']), None);
        // The largest length, far past any blob.
        assert_eq!(
            bookmark_chain(&[0xff, 0xff, 0xff, 0xff, 0x01, 0x01, 0, 0, b'a', b'b']),
            None
        );
        // A zero length is not a component.
        assert_eq!(bookmark_chain(&[0, 0, 0, 0, 0x01, 0x01, 0, 0]), None);
        // The component magic is 0x0101; records with another magic never chain and
        // never decode, so the blob as a whole is refused.
        let mut other_magic = b"book\x00\x00\x00\x00".to_vec();
        push_record(&mut other_magic, 0x0102, b"tmp");
        push_record(&mut other_magic, 0x0102, b"x");
        push_record(&mut other_magic, 0x0102, b"y.pdf");
        assert_eq!(bookmark_chain(&other_magic), None);
        // A component containing a NUL cannot be an on-disk name.
        let mut with_nul = b"book\x00\x00\x00\x00".to_vec();
        push_record(&mut with_nul, 0x0101, b"tmp");
        push_record(&mut with_nul, 0x0101, b"a\x00b");
        push_record(&mut with_nul, 0x0101, b"y.pdf");
        assert_eq!(bookmark_chain(&with_nul), None);
        // A blob over the size cap is refused before any scanning.
        let huge = vec![0u8; super::MAX_BOOKMARK_BYTES + 1];
        assert_eq!(bookmark_chain(&huge), None);
    }

    /// An NFD full-path record ahead of the component chain does not disturb the
    /// chain: only 0x0101 records chain, and the padding between them is stepped over.
    #[cfg(unix)]
    #[test]
    fn bookmark_chain_finds_components_behind_other_records() {
        let directory = std::env::temp_dir().join(format!("fmv-pad-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("create the directory");
        let file = directory.join("doc.pdf");
        std::fs::write(&file, b"%PDF-1.4\n").expect("create the file");
        let names = components_of(&file);
        let mut data = b"book\x00\x00\x00\x00".to_vec();
        push_record(&mut data, 0x0105, b"/an/nfd/full/path/doc.pdf");
        for name in &names {
            push_record(&mut data, 0x0101, name.as_bytes());
        }
        assert_eq!(bookmark_chain(&data), Some(file));
        std::fs::remove_dir_all(&directory).expect("clean up");
    }

    #[test]
    fn rejects_non_literal_components() {
        for invalid in [&b".."[..], b"folder/name", b"\xff"] {
            assert_eq!(
                super::absolute_path(&[b"tmp", invalid, b"document.md"]),
                None
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn rejects_two_distinct_existing_candidates() {
        let directory = std::env::temp_dir().join(format!("fmv-ambiguous-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let first = directory.join("one.md");
        let second = directory.join("two.md");
        std::fs::write(&first, "first").unwrap();
        let mut data = blob(&components_of(&first), first.to_str().unwrap());
        for name in components_of(&second) {
            push_record(&mut data, 0x0101, name.as_bytes());
        }
        assert_eq!(bookmark_chain(&data), Some(first));
        std::fs::write(&second, "second").unwrap();
        assert_eq!(bookmark_chain(&data), None);
        std::fs::remove_dir_all(&directory).unwrap();
    }
}
