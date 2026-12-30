use std::process::Command;

/// Error message box. Blocks until it is closed. There is no box that every system has, so the text also goes to the
/// terminal.
pub fn alert(title: &str, text: &str) {
    eprintln!("{title}: {text}");
    let ways: [&[&str]; 3] = [
        &["zenity", "--error", "--no-markup", "--title", title, "--text", text],
        &["kdialog", "--title", title, "--error", text],
        &["xmessage", "-center", "-title", title, text],
    ];
    // Each of them ends with an error if it could not show anything.
    _ = ways.iter().any(|w| Command::new(w[0]).args(&w[1..]).status().is_ok_and(|s| s.success()));
}
