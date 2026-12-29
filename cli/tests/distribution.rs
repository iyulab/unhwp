//! The body of a distribution document is encrypted, and the file holds a notice in its place. The
//! commands write the notice, and say on standard error that it is not the document.

use std::io::{Cursor, Write};
use std::path::Path;
use std::process::{Command, Output};

const DISTRIBUTION: u32 = 1 << 2;

fn hwp5(flags: u32) -> Vec<u8> {
    let mut header = vec![0u8; 256];
    header[..17].copy_from_slice(b"HWP Document File");
    header[32..36].copy_from_slice(&[0, 0, 0, 5]);
    header[36..40].copy_from_slice(&flags.to_le_bytes());

    let record = |tag: u32, level: u32, data: &[u8]| {
        let head = tag | (level << 10) | ((data.len() as u32) << 20);
        [&head.to_le_bytes()[..], data].concat()
    };
    let text: Vec<u8> = "The notice\r"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let section = [record(0x42, 0, &[0; 24]), record(0x43, 1, &text)].concat();

    let mut cfb = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    cfb.create_storage("/BodyText").unwrap();
    for (name, bytes) in [
        ("/FileHeader", &header),
        ("/DocInfo", &Vec::new()),
        ("/BodyText/Section0", &section),
    ] {
        cfb.create_stream(name).unwrap().write_all(bytes).unwrap();
    }
    cfb.flush().unwrap();
    cfb.into_inner().into_inner()
}

fn unhwp(dir: &Path, args: &[&str]) -> Output {
    let output = Command::new(env!("CARGO_BIN_EXE_unhwp"))
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    output
}

#[test]
fn every_command_says_that_the_notice_is_not_the_document() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("in.hwp"), hwp5(DISTRIBUTION)).unwrap();
    for args in [
        &["in.hwp", "out"][..],
        &["convert", "in.hwp"],
        &["markdown", "in.hwp"],
        &["text", "in.hwp"],
        &["json", "in.hwp"],
        &["tables", "in.hwp"],
        &["extract", "in.hwp"],
    ] {
        let output = unhwp(dir.path(), args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            stderr.matches("is encrypted").count(),
            1,
            "{args:?}: {stderr}"
        );
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(!stdout.contains("is encrypted"), "{args:?}: {stdout}");
    }
    assert!(unhwp(dir.path(), &["convert", "in.hwp", "--quiet"])
        .stderr
        .is_empty());
}

#[test]
fn nothing_is_said_of_a_document_that_was_read() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("in.hwp"), hwp5(0)).unwrap();
    for command in ["convert", "text"] {
        let output = unhwp(dir.path(), &[command, "in.hwp"]);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!stderr.contains("Warning"), "{stderr}");
    }
}
