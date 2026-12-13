//! Synthetic documents built in memory. No files, viewers or URLs are opened.
use super::pdf::extract;
use flate2::{Compression, write::ZlibEncoder};
use std::io::Write;

fn fixture(body: &[u8], compressed: bool, extra: &str) -> Vec<u8> {
    let mut bytes = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (n,object) in [
        format!("<< /Type /Catalog /Pages 2 0 R {extra} >>"),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into()
    ].into_iter().enumerate(){
        offsets.push(bytes.len());
        writeln!(bytes,"{} 0 obj\n{object}\nendobj",n+1).unwrap();
    }
    offsets.push(bytes.len());
    let payload = if compressed {
        let mut writer = ZlibEncoder::new(Vec::new(), Compression::fast());
        writer.write_all(body).unwrap();
        writer.finish().unwrap()
    } else {
        body.to_vec()
    };
    let filter = if compressed {
        "/Filter /FlateDecode"
    } else {
        ""
    };
    writeln!(
        bytes,
        "5 0 obj\n<< /Length {} {filter} >>\nstream",
        payload.len()
    )
    .unwrap();
    bytes.extend(payload);
    bytes.extend_from_slice(b"\nendstream\nendobj\n");
    let start = bytes.len();
    bytes.extend_from_slice(b"xref\n0 6\n0000000000 65535 f \n");
    for offset in offsets {
        writeln!(bytes, "{offset:010} 00000 n ").unwrap();
    }
    writeln!(
        bytes,
        "trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{start}\n%%EOF"
    )
    .unwrap();
    bytes
}

#[test]
fn extracts_only_referenced_plain_and_flate_text() {
    for compressed in [false, true] {
        let example = fixture(
            br"BT /F1 12 Tf 40 760 Td (API \(1.2\)) Tj 0 -14 Td (Only text.) Tj ET",
            compressed,
            "",
        );
        assert_eq!(extract(&example).unwrap(), "API (1.2)\nOnly text.");
    }
}

#[test]
fn rejects_active_hidden_unreferenced_malformed_and_oversized_content() {
    for body in [
        "BT /F1 12 Tf 3 Tr (hidden) Tj ET",
        "BT /F1 12 Tf (unfinished) Tj",
        "BT /F1 12 Tf (한글) Tj ET",
        "BT /F1 12 Tf (valid) Tj ET /JavaScript",
        "BT /F2 12 Tf (wrong font) Tj ET",
        "BT /F1 12 Tf (wrapped) Tj ET stream",
        "BT /F1 12 Tf <6869> Tj ET",
        "BT /F1 12 Tf [(kerning)] TJ ET",
    ] {
        assert!(
            extract(&fixture(body.as_bytes(), false, "")).is_err(),
            "{body}"
        );
    }
    let valid = b"BT /F1 12 Tf (normal) Tj ET";
    for extra in [
        "/OpenAction 8 0 R",
        "/Encrypt 5 0 R",
        "/Pages 2 0 R",
        "/AA <<>>",
    ] {
        assert!(extract(&fixture(valid, false, extra)).is_err());
    }
    let mut oversized = valid.to_vec();
    oversized.resize(70_000, b' ');
    assert!(extract(&fixture(&oversized, true, "")).is_err());
    let mut corrupted = fixture(valid, false, "");
    let pos = corrupted.windows(4).position(|w| w == b"xref").unwrap();
    corrupted[pos] = b'?';
    assert!(extract(&corrupted).is_err());
    let original = fixture(valid, true, "");
    for required in [
        b"/Type /Catalog".as_slice(),
        b"/Count 1",
        b"/Subtype /Type1",
    ] {
        let mut missing = original.clone();
        let start = missing
            .windows(required.len())
            .position(|w| w == required)
            .unwrap();
        missing[start..start + required.len()].fill(b' ');
        assert!(extract(&missing).is_err());
    }
    for i in (0..original.len() - 8).step_by(17) {
        assert!(extract(&original[..i]).is_err());
    }
}
