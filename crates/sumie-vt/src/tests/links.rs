use sumie_core::CellPosition;

use crate::Terminal;

#[test]
fn existing_paths_are_links_beside_cjk_text_and_other_words() {
    for (text, column, expected) in [
        ("see /etc/passwd:3 and more", 6, Some("/etc/passwd:3")),
        ("see /etc/passwd:3 and more", 20, None),
        ("檔案/etc/passwd就是", 8, Some("/etc/passwd")),
        ("檔案/etc/passwd。", 8, Some("/etc/passwd")),
        ("(/etc/passwd)", 5, Some("/etc/passwd")),
        ("`/etc/`", 3, Some("/etc/")),
        ("see /no/such/file", 8, None),
    ] {
        let mut terminal = Terminal::new(40, 2).unwrap();
        terminal.write(text.as_bytes());
        let hit = CellPosition { row: 0, column };
        let found = terminal.link_at(hit, "host", &mut Vec::new()).unwrap();
        let label = found.map(|(_, span)| terminal.selection_text(span).unwrap());
        assert_eq!(label.as_deref(), expected, "hit={column}, text={text:?}");
    }
}

#[test]
fn a_path_with_a_cjk_name_is_one_link() {
    let path = std::env::temp_dir().join(format!("sumie-{}-變更清單.md", std::process::id()));
    std::fs::write(&path, "").unwrap();
    let path = path.to_str().unwrap();
    for text in [
        path.to_owned(),
        format!("檔案：{path}。"),
        format!("看{path}"),
    ] {
        let mut terminal = Terminal::new(200, 2).unwrap();
        terminal.write(text.as_bytes());
        let hit = CellPosition { row: 0, column: 12 };
        let found = terminal.link_at(hit, "host", &mut Vec::new()).unwrap();
        let label = found.map(|(_, span)| terminal.selection_text(span).unwrap());
        assert_eq!(label.as_deref(), Some(path), "text={text:?}");
    }
    std::fs::remove_file(path).unwrap();
}
