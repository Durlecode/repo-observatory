use std::fs;

use repo_observatory::tree::{
    is_sensitive_filename, list_directory, read_file_preview, TreeEntryKind, MAX_DIRECTORY_ENTRIES,
    MAX_PREVIEW_BYTES,
};
use serde_json::{json, Value};

#[test]
fn lists_directories_sorted_folders_first_hiding_git_and_dimming_noisy_dirs() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join(".git/objects")).unwrap();
    fs::create_dir_all(root.join("src/components")).unwrap();
    fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
    fs::write(root.join("README.md"), "# Hello\n").unwrap();
    fs::write(root.join(".env"), "SECRET=1\n").unwrap();
    fs::write(root.join(".env.example"), "SECRET=placeholder\n").unwrap();
    fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();

    let listing = list_directory(root, None).unwrap();
    assert_eq!(listing.path, "");
    assert!(!listing.truncated);

    // `.git` is never exposed.
    assert!(!listing.entries.iter().any(|entry| entry.name == ".git"));

    // Folders come before files, sorted case-insensitively.
    let names: Vec<(&str, TreeEntryKind)> = listing
        .entries
        .iter()
        .map(|entry| (entry.name.as_str(), entry.kind))
        .collect();
    assert_eq!(
        names,
        vec![
            ("node_modules", TreeEntryKind::Dir),
            ("src", TreeEntryKind::Dir),
            (".env", TreeEntryKind::File),
            (".env.example", TreeEntryKind::File),
            ("README.md", TreeEntryKind::File),
        ]
    );

    let node_modules = listing
        .entries
        .iter()
        .find(|entry| entry.name == "node_modules")
        .unwrap();
    assert!(node_modules.dimmed);
    let src = listing
        .entries
        .iter()
        .find(|entry| entry.name == "src")
        .unwrap();
    assert!(!src.dimmed);

    let env = listing
        .entries
        .iter()
        .find(|entry| entry.name == ".env")
        .unwrap();
    assert!(env.sensitive);
    let env_example = listing
        .entries
        .iter()
        .find(|entry| entry.name == ".env.example")
        .unwrap();
    assert!(!env_example.sensitive);

    let sub = list_directory(root, Some("src")).unwrap();
    assert_eq!(sub.path, "src");
    assert_eq!(sub.entries[0].path, "src/components");
    assert_eq!(sub.entries[1].path, "src/main.rs");

    // Verify camelCase serialization matches the frontend TypeScript contract.
    let serialized: Value = serde_json::to_value(&listing).unwrap();
    assert_eq!(serialized["truncated"], json!(false));
    assert!(serialized["entries"][2]["sizeBytes"].is_number());
    assert_eq!(serialized["entries"][2]["sensitive"], json!(true));
    assert!(serialized["entries"][1].get("dimmed").is_none());
}

#[test]
fn reads_text_binary_sensitive_and_truncated_utf8_boundary_previews() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();

    fs::write(root.join("notes.txt"), "alpha\nbeta\n").unwrap();
    let text = read_file_preview(root, "notes.txt").unwrap();
    assert!(!text.binary);
    assert!(!text.truncated);
    assert!(!text.sensitive);
    assert_eq!(text.size_bytes, 11);
    assert_eq!(text.content, "alpha\nbeta\n");

    fs::write(root.join(".env.local"), "TOKEN=abc\n").unwrap();
    let secret = read_file_preview(root, ".env.local").unwrap();
    assert!(secret.sensitive);
    assert!(!secret.binary);

    fs::write(root.join("image.bin"), [0x89, 0x50, 0x4e, 0x47, 0x00, 0x01]).unwrap();
    let binary = read_file_preview(root, "image.bin").unwrap();
    assert!(binary.binary);
    assert!(binary.content.is_empty());
    assert_eq!(binary.size_bytes, 6);

    // Construct a file whose 4-byte UTF-8 sequence straddles MAX_PREVIEW_BYTES.
    let mut big = vec![b'a'; (MAX_PREVIEW_BYTES as usize) - 1];
    big.extend_from_slice("é".as_bytes()); // 2 bytes: crosses boundary
    big.extend_from_slice(b"tail");
    fs::write(root.join("large.txt"), &big).unwrap();

    let preview = read_file_preview(root, "large.txt").unwrap();
    assert!(!preview.binary);
    assert!(preview.truncated);
    assert_eq!(preview.size_bytes, big.len() as u64);
    assert_eq!(preview.content.len(), (MAX_PREVIEW_BYTES as usize) - 1);

    assert!(is_sensitive_filename("private.pem"));
    assert!(is_sensitive_filename("server.key"));
    assert!(is_sensitive_filename("id_ed25519"));
    assert!(!is_sensitive_filename("id_ed25519.pub"));
    assert!(!is_sensitive_filename(".env.template"));
}

#[test]
fn blocks_traversal_git_metadata_absolute_paths_and_symlinks() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    let outside = dir.path().join("outside");
    fs::create_dir_all(repo.join(".git")).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(repo.join(".git/config"), "[core]\n").unwrap();
    fs::write(outside.join("secret.txt"), "outside\n").unwrap();

    for bad in [
        "../outside/secret.txt",
        ".git/config",
        ".GIT/config",
        "/etc/passwd",
        "src\\main.rs",
        "a/../b",
        "",
    ] {
        assert!(
            read_file_preview(&repo, bad).is_err(),
            "expected rejection for {bad:?}"
        );
    }

    for bad_dir in ["../outside", ".git", ".git/objects", "/etc", "a/./b"] {
        assert!(
            list_directory(&repo, Some(bad_dir)).is_err(),
            "expected directory rejection for {bad_dir:?}"
        );
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(outside.join("secret.txt"), repo.join("escape-file")).unwrap();
        symlink(&outside, repo.join("escape-dir")).unwrap();

        let listing = list_directory(&repo, None).unwrap();
        let sym = listing
            .entries
            .iter()
            .find(|entry| entry.name == "escape-file")
            .unwrap();
        assert_eq!(sym.kind, TreeEntryKind::Symlink);

        assert!(read_file_preview(&repo, "escape-file").is_err());
        assert!(list_directory(&repo, Some("escape-dir")).is_err());
        assert!(read_file_preview(&repo, "escape-dir/secret.txt").is_err());
    }
}

#[test]
fn truncates_large_directories_at_entry_cap() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..(MAX_DIRECTORY_ENTRIES + 12) {
        fs::write(dir.path().join(format!("file-{i:04}.txt")), "x").unwrap();
    }
    let listing = list_directory(dir.path(), None).unwrap();
    assert_eq!(listing.entries.len(), MAX_DIRECTORY_ENTRIES);
    assert!(listing.truncated);
}
