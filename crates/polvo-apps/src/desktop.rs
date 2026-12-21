//! Entrada de aplicativo (arquivo `.desktop`) — parse real.
//!
//! Segue a especificação freedesktop.org "Desktop Entry", só o grupo
//! `[Desktop Entry]`:
//!
//! - Chaves localizadas: `Name[pt_BR]` / `Name[pt]` antes de `Name`.
//! - `Exec` com códigos de campo (`%f`, `%F`, `%u`, `%U`, `%i`, `%c`,
//!   `%k`, ...) removidos e aspas respeitadas (o lançamento é sem
//!   arquivos; o app abre vazio).
//! - `NoDisplay`, `Hidden`, `OnlyShowIn`, `NotShowIn`, `TryExec` e
//!   `Type` respeitados (o catálogo filtra; o parse só registra).
//! - Seções `[Desktop Action ...]` depois do grupo principal são
//!   ignoradas (ex.: `libreoffice-startcenter.desktop`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Uma entrada de aplicativo lida de um arquivo `.desktop`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopEntry {
    /// Id: nome do arquivo sem `.desktop` (ex.: "vim",
    /// "org.gnome.Epiphany").
    pub id: String,
    /// Caminho do arquivo `.desktop`.
    pub path: PathBuf,
    pub name: String,
    pub generic_name: Option<String>,
    pub comment: Option<String>,
    /// Linha de comando (`Exec`), com códigos de campo removidos.
    pub exec: String,
    /// Nome de ícone ou caminho absoluto.
    pub icon: Option<String>,
    pub categories: Vec<String>,
    pub keywords: Vec<String>,
    /// Precisa de terminal (o lançador envolve com o terminal).
    pub terminal: bool,
    /// Não mostrar em menus (mas pode ser lançado por id).
    pub no_display: bool,
    /// Entrada desativada.
    pub hidden: bool,
    /// Programa que precisa existir para o app ser válido.
    pub try_exec: Option<String>,
    pub only_show_in: Vec<String>,
    pub not_show_in: Vec<String>,
    /// `Type` do arquivo (o catálogo só aceita "Application").
    pub entry_type: String,
    /// `StartupWMClass` ou, sem ele, o `id` — para casar janelas
    /// do Niri (app_id) com o app.
    pub app_id: String,
}

impl DesktopEntry {
    /// Entrada mínima (capturas de evidência e testes com
    /// catálogo controlado); o resto nasce vazio/desligado.
    pub fn new(id: &str, name: &str, exec: &str) -> Self {
        Self {
            id: id.to_string(),
            path: PathBuf::new(),
            name: name.to_string(),
            generic_name: None,
            comment: None,
            exec: exec.to_string(),
            icon: None,
            categories: Vec::new(),
            keywords: Vec::new(),
            terminal: false,
            no_display: false,
            hidden: false,
            try_exec: None,
            only_show_in: Vec::new(),
            not_show_in: Vec::new(),
            entry_type: "Application".to_string(),
            app_id: id.to_string(),
        }
    }
}

impl DesktopEntry {
    /// Nome para exibição.
    pub fn display_name(&self) -> &str {
        &self.name
    }

    /// O app deve aparecer na grade/menus?
    pub fn should_show(&self) -> bool {
        if self.hidden || self.no_display {
            return false;
        }
        if self.entry_type != "Application" {
            return false;
        }
        if self.exec.trim().is_empty() {
            return false;
        }
        // OnlyShowIn/NotShowIn contra o ambiente atual.
        let desktops = current_desktops();
        if !self.only_show_in.is_empty() {
            // Desvio documentado: sem XDG_CURRENT_DESKTOP definido,
            // ignora OnlyShowIn (mostra) — num desktop novo, esconder
            // apps só porque listam "GNOME" seria pior que mostrar.
            if !desktops.is_empty()
                && !self
                    .only_show_in
                    .iter()
                    .any(|d| desktops.iter().any(|c| c == d) || d == "Polvo")
            {
                return false;
            }
        }
        if self
            .not_show_in
            .iter()
            .any(|d| desktops.iter().any(|c| c == d) || d == "Polvo")
        {
            return false;
        }
        // TryExec: o programa precisa existir.
        if let Some(prog) = &self.try_exec {
            if !program_exists(prog) {
                return false;
            }
        }
        true
    }
}

/// Ambientes atuais (`XDG_CURRENT_DESKTOP`, separado por `:`).
pub fn current_desktops() -> Vec<String> {
    std::env::var("XDG_CURRENT_DESKTOP")
        .ok()
        .map(|v| {
            v.split(':')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// O programa existe? Caminho absoluto/relativo com `/` → existe e
/// é executável; senão, procura no `PATH`.
pub fn program_exists(prog: &str) -> bool {
    if prog.contains('/') {
        let p = Path::new(prog);
        p.exists() && is_executable(p)
    } else {
        std::env::var("PATH").ok().is_some_and(|path| {
            path.split(':').any(|dir| {
                let p = Path::new(dir).join(prog);
                p.exists() && is_executable(&p)
            })
        })
    }
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(p: &Path) -> bool {
    p.exists()
}

/// Parse de um arquivo `.desktop`. `None` se o arquivo não tem
/// grupo `[Desktop Entry]` válido (sem `Name` ou sem `Exec`).
pub fn parse_desktop_file(path: &Path) -> Option<DesktopEntry> {
    let text = std::fs::read_to_string(path).ok()?;
    parse_desktop_text(&text, path)
}

/// Parse do conteúdo (testável sem arquivo).
pub fn parse_desktop_text(text: &str, path: &Path) -> Option<DesktopEntry> {
    let mut in_entry = false;
    let mut seen_entry = false;
    let mut map: HashMap<String, String> = HashMap::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_entry = line == "[Desktop Entry]";
            if in_entry {
                seen_entry = true;
            }
            continue;
        }
        if !in_entry {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        // Última ocorrência vence (ex.: libreoffice-startcenter tem
        // Name repetido por engano em ações; aqui só o grupo conta).
        map.insert(key.trim().to_string(), value.trim().to_string());
    }
    if !seen_entry {
        return None;
    }
    let name = localized(&map, "Name")?;
    let exec = map.get("Exec").cloned().unwrap_or_default();
    if exec.trim().is_empty() {
        return None;
    }
    let id = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let entry_type = map
        .get("Type")
        .cloned()
        .unwrap_or_else(|| "Application".to_string());
    let app_id = map
        .get("StartupWMClass")
        .cloned()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| id.clone());
    Some(DesktopEntry {
        id,
        path: path.to_path_buf(),
        name,
        generic_name: localized(&map, "GenericName"),
        comment: localized(&map, "Comment"),
        exec: strip_field_codes(&exec),
        icon: map.get("Icon").cloned().filter(|s| !s.is_empty()),
        categories: split_list(map.get("Categories").map(String::as_str).unwrap_or("")),
        keywords: split_list(map.get("Keywords").map(String::as_str).unwrap_or("")),
        terminal: parse_bool(map.get("Terminal").map(String::as_str).unwrap_or("false")),
        no_display: parse_bool(map.get("NoDisplay").map(String::as_str).unwrap_or("false")),
        hidden: parse_bool(map.get("Hidden").map(String::as_str).unwrap_or("false")),
        try_exec: map.get("TryExec").cloned().filter(|s| !s.is_empty()),
        only_show_in: split_list(map.get("OnlyShowIn").map(String::as_str).unwrap_or("")),
        not_show_in: split_list(map.get("NotShowIn").map(String::as_str).unwrap_or("")),
        entry_type,
        app_id,
    })
}

/// Chave localizada: `Key[pt_BR]`, `Key[pt]`, depois `Key`.
fn localized(map: &HashMap<String, String>, key: &str) -> Option<String> {
    for suffix in ["[pt_BR]", "[pt]"] {
        let full = format!("{key}{suffix}");
        if let Some(v) = map.get(&full).filter(|v| !v.trim().is_empty()) {
            return Some(v.clone());
        }
    }
    map.get(key).cloned().filter(|v| !v.trim().is_empty())
}

fn split_list(value: &str) -> Vec<String> {
    value
        .split(';')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn parse_bool(value: &str) -> bool {
    value.trim().eq_ignore_ascii_case("true")
}

/// Remove códigos de campo do `Exec` (`%f`, `%F`, `%u`, `%U`, `%i`,
/// `%c`, `%k`, `%d`, `%D`, `%n`, `%N`, `%v`, `%m`); `%%` vira `%`.
pub fn strip_field_codes(exec: &str) -> String {
    let mut out = String::with_capacity(exec.len());
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('%') => out.push('%'),
            Some(c2) => {
                // Código de campo: descarta os dois caracteres.
                let _ = c2;
            }
            None => out.push('%'),
        }
    }
    out
}

/// Divide o `Exec` em argv, respeitando aspas simples/duplas e
/// escapes com `\` (fora de aspas, `\` escapa o próximo char;
/// dentro de aspas duplas, só `"` e `\`; dentro de simples, nada).
pub fn split_exec(exec: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut has_token = false;
    let mut chars = exec.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\'' if !in_double => {
                in_single = !in_single;
                has_token = true;
            }
            '"' if !in_single => {
                in_double = !in_double;
                has_token = true;
            }
            '\\' if !in_single => {
                if in_double {
                    match chars.peek() {
                        Some('"') | Some('\\') => {
                            cur.push(chars.next().unwrap());
                            has_token = true;
                        }
                        _ => cur.push('\\'),
                    }
                } else if let Some(next) = chars.next() {
                    cur.push(next);
                    has_token = true;
                } else {
                    cur.push('\\');
                }
            }
            c if c.is_whitespace() && !in_single && !in_double => {
                if has_token {
                    args.push(std::mem::take(&mut cur));
                    has_token = false;
                }
            }
            c => {
                cur.push(c);
                has_token = true;
            }
        }
    }
    if has_token {
        args.push(cur);
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_vim_desktop() {
        let entry = parse_desktop_file(Path::new("/usr/share/applications/vim.desktop"))
            .expect("vim.desktop existe neste host");
        assert_eq!(entry.id, "vim");
        assert_eq!(entry.name, "Vim");
        assert_eq!(entry.generic_name.as_deref(), Some("Text Editor"));
        // Comment[pt_BR] existe e vence o Comment base (localização).
        assert_eq!(entry.comment.as_deref(), Some("Edite arquivos de texto"));
        assert_eq!(entry.exec, "vim ");
        assert!(entry.terminal);
        assert_eq!(entry.icon.as_deref(), Some("gvim"));
        assert!(entry.categories.contains(&"TextEditor".to_string()));
        assert!(entry.keywords.contains(&"editor".to_string()));
        assert_eq!(entry.try_exec.as_deref(), Some("vim"));
        assert_eq!(entry.entry_type, "Application");
        // TryExec=vim e o binário vim NÃO está instalado neste host:
        // o app parseia, mas não deve aparecer (regra do TryExec).
        assert!(!entry.should_show());
    }

    #[test]
    fn parses_real_libreoffice_startcenter() {
        // Tem seções [Desktop Action] depois do grupo principal: os
        // Name/Exec das ações NÃO podem vazar para a entrada.
        let entry = parse_desktop_file(Path::new(
            "/usr/share/applications/libreoffice-startcenter.desktop",
        ))
        .expect("libreoffice-startcenter.desktop existe neste host");
        assert_eq!(entry.name, "LibreOffice");
        assert_eq!(entry.exec, "libreoffice ");
        assert!(!entry.terminal);
        assert_eq!(entry.icon.as_deref(), Some("libreoffice-startcenter"));
    }

    #[test]
    fn localized_name_prefers_pt_br() {
        let text = "[Desktop Entry]\nName[pt_BR]=Editor\nName[pt]=Editor PT\nName=Editor EN\nExec=foo\nType=Application\n";
        let e = parse_desktop_text(text, Path::new("/x/foo.desktop")).unwrap();
        assert_eq!(e.name, "Editor");
        let text2 =
            "[Desktop Entry]\nName[pt]=Editor PT\nName=Editor EN\nExec=foo\nType=Application\n";
        let e2 = parse_desktop_text(text2, Path::new("/x/foo.desktop")).unwrap();
        assert_eq!(e2.name, "Editor PT");
    }

    #[test]
    fn missing_name_or_exec_is_none() {
        assert!(parse_desktop_text(
            "[Desktop Entry]\nName=Só nome\nType=Application\n",
            Path::new("/x/a.desktop")
        )
        .is_none());
        assert!(
            parse_desktop_text("[Other]\nName=X\nExec=y\n", Path::new("/x/a.desktop")).is_none()
        );
        assert!(parse_desktop_text("", Path::new("/x/a.desktop")).is_none());
    }

    #[test]
    fn hidden_and_nodisplay_do_not_show() {
        let base = "[Desktop Entry]\nName=X\nExec=x\nType=Application\n";
        let e = parse_desktop_text(base, Path::new("/x/a.desktop")).unwrap();
        assert!(e.should_show());
        let e = parse_desktop_text(
            &format!("{base}NoDisplay=true\n"),
            Path::new("/x/a.desktop"),
        )
        .unwrap();
        assert!(!e.should_show());
        let e =
            parse_desktop_text(&format!("{base}Hidden=true\n"), Path::new("/x/a.desktop")).unwrap();
        assert!(!e.should_show());
        let e =
            parse_desktop_text(&format!("{base}Type=Link\n"), Path::new("/x/a.desktop")).unwrap();
        assert!(!e.should_show());
    }

    #[test]
    fn tryexec_missing_hides_entry() {
        let e = parse_desktop_text(
            "[Desktop Entry]\nName=X\nExec=x\nType=Application\nTryExec=/definitivamente/inexistente/prog\n",
            Path::new("/x/a.desktop"),
        )
        .unwrap();
        assert!(!e.should_show());
        let e = parse_desktop_text(
            "[Desktop Entry]\nName=X\nExec=x\nType=Application\nTryExec=/bin/true\n",
            Path::new("/x/a.desktop"),
        )
        .unwrap();
        assert!(e.should_show());
    }

    #[test]
    fn strip_field_codes_removes_all_codes() {
        assert_eq!(strip_field_codes("app %f %F %u %U"), "app    ");
        assert_eq!(strip_field_codes("app %%f"), "app %f");
        assert_eq!(strip_field_codes("app %i %c %k"), "app   ");
        assert_eq!(strip_field_codes("100%"), "100%");
        assert_eq!(strip_field_codes("app"), "app");
    }

    #[test]
    fn split_exec_respects_quotes() {
        assert_eq!(split_exec("foot -e vim"), vec!["foot", "-e", "vim"]);
        assert_eq!(
            split_exec("myapp \"two words\" 'single quoted'"),
            vec!["myapp", "two words", "single quoted"]
        );
        assert_eq!(split_exec("app a\\ b"), vec!["app", "a b"]);
        assert_eq!(split_exec("app \"a\\\"b\""), vec!["app", "a\"b"]);
        assert_eq!(split_exec("  spaced   out  "), vec!["spaced", "out"]);
        assert!(split_exec("").is_empty());
    }

    #[test]
    fn program_exists_checks_path() {
        assert!(program_exists("/bin/true"));
        assert!(!program_exists("/definitivamente/inexistente/x"));
        assert!(program_exists("true"));
        assert!(!program_exists("definitivamente-inexistente-polvo"));
    }
}
