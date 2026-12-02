
use std::{path::{Path, PathBuf}, process::Command};
use super::{JAVA_BIN, JAVAC_BIN, PathExt};

#[cfg(target_os = "macos")]
const FIND_CMD: &str = "/usr/libexec/java_home";

#[cfg(target_os = "windows")]
const FIND_CMD: &str = "where";

#[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
const FIND_CMD: &str = "which";

/// Attempts to find the JAVA_HOME directory
/// based on common installation locations on macOS, Linux, and Windows.
///
/// Code inspired by <https://github.com/astonbitecode/java-locator/>.
pub fn find_java_home() -> Option<PathBuf> {
    let mut command = Command::new(FIND_CMD);

    #[cfg(not(target_os = "macos"))] {
        command.arg("java");
    }

    let cmd_output = command.output().map_err(|error| {
        eprintln!("Command '{FIND_CMD}' not found. Error: {error}");
    }).ok()?;
    if !cmd_output.status.success() {
        eprintln!("Java is not installed, or is missing from the system PATH.");
        return None;
    }
    let stdout = String::from_utf8_lossy(&cmd_output.stdout);
    #[cfg(target_os = "macos")]
    let found = validate_java_home(PathBuf::from(stdout.trim()));
    #[cfg(not(target_os = "macos"))]
    let found = select_java_home_from_paths(stdout.lines(), query_java_home_property);
    if found.is_none() {
        eprintln!("Java is not installed, or is missing from the system PATH.");
    }
    found
}

fn has_bin(home: &Path, bin_name: &str) -> bool {
    home.join("bin").join(bin_name).path_if_exists().is_some()
}

fn validate_java_home(home: PathBuf) -> Option<PathBuf> {
    let home = home.path_if_exists()?;
    if !has_bin(&home, JAVA_BIN) {
        return None;
    }
    if !has_bin(&home, JAVAC_BIN) && home.file_name().is_some_and(|n| n.eq_ignore_ascii_case("jre")) {
        if let Some(parent) = home.parent().filter(|p| has_bin(p, JAVA_BIN) && has_bin(p, JAVAC_BIN)) {
            return Some(parent.to_path_buf());
        }
    }
    Some(home)
}

#[cfg(any(not(target_os = "macos"), test))]
fn select_java_home_from_paths<'a, I, F>(lines: I, mut fallback_query: F) -> Option<PathBuf>
where
    I: IntoIterator<Item = &'a str>,
    F: FnMut(&Path) -> Option<PathBuf>,
{
    let candidates: Vec<&str> = lines.into_iter().map(str::trim).filter(|l| !l.is_empty()).collect();
    let mut jre_fallback = None;
    let mut selected = None;
    for line in &candidates {
        if let Some(home) = resolve_java_candidate(Path::new(line), &mut fallback_query) {
            if has_bin(&home, JAVAC_BIN) {
                selected = Some(home);
                break;
            }
            jre_fallback.get_or_insert(home);
        }
    }
    let selected = selected.or(jre_fallback)?;
    if candidates.len() > 1 {
        eprintln!(
            "Selected JAVA_HOME '{}' from {} discovered Java locations:\n\t{}",
            selected.display(),
            candidates.len(),
            candidates.join("\n\t"),
        );
    }
    Some(selected)
}

#[cfg(any(not(target_os = "macos"), test))]
fn resolve_java_candidate<F: FnMut(&Path) -> Option<PathBuf>>(
    candidate: &Path,
    fallback_query: &mut F,
) -> Option<PathBuf> {
    let candidate = candidate.path_if_exists()?;
    let mut resolved = candidate.to_path_buf();
    for _ in 0..40 {
        let Ok(target) = resolved.read_link() else { break };
        if target.is_absolute() {
            resolved = target;
        } else {
            resolved.pop();
            resolved.push(target);
        }
    }
    let direct_home = resolved
        .parent()
        .filter(|bin| bin.file_name().is_some_and(|n| n.eq_ignore_ascii_case("bin")))
        .and_then(Path::parent)
        .and_then(|home| validate_java_home(home.to_path_buf()));

    if let Some(home) = direct_home {
        if has_bin(&home, JAVAC_BIN) {
            return Some(home);
        }
        if let Some(queried) = fallback_query(candidate).and_then(validate_java_home) {
            if has_bin(&queried, JAVAC_BIN) {
                return Some(queried);
            }
        }
        return Some(home);
    }
    fallback_query(candidate).and_then(validate_java_home)
}

#[cfg(not(target_os = "macos"))]
fn query_java_home_property(java_exec: &Path) -> Option<PathBuf> {
    let out = Command::new(java_exec).args(["-XshowSettings:properties", "-version"]).output().ok()?;
    out.status.success().then_some(())?;
    parse_java_home_property(&String::from_utf8_lossy(&out.stderr))
        .or_else(|| parse_java_home_property(&String::from_utf8_lossy(&out.stdout)))
}

#[cfg(any(not(target_os = "macos"), test))]
fn parse_java_home_property(output: &str) -> Option<PathBuf> {
    output.lines().find_map(|line| {
        let path = line.trim().strip_prefix("java.home")?.trim_start().strip_prefix('=')?.trim();
        (!path.is_empty()).then(|| PathBuf::from(path))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn resolves_jdk_shims_and_exe_names() {
        let root = std::env::temp_dir().join(format!("android_build_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);

        let jre = root.join("jre-only");
        fs::create_dir_all(jre.join("bin")).unwrap();
        fs::write(jre.join("bin").join(JAVA_BIN), b"").unwrap();

        let jdk = root.join("jdk8");
        let jdk_jre = jdk.join("jre");
        for dir in [jdk.join("bin"), jdk_jre.join("bin"), root.join("jdk21").join("bin")] {
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(JAVA_BIN), b"").unwrap();
        }
        fs::write(jdk.join("bin").join(JAVAC_BIN), b"").unwrap();
        fs::write(root.join("jdk21").join("bin").join(JAVAC_BIN), b"").unwrap();

        let shim_java = root.join("Oracle").join("Java").join("javapath").join(JAVA_BIN);
        fs::create_dir_all(shim_java.parent().unwrap()).unwrap();
        fs::write(&shim_java, b"").unwrap();

        let paths = [
            shim_java,
            jre.join("bin").join(JAVA_BIN),
            jdk_jre.join("bin").join(JAVA_BIN),
            root.join("jdk21").join("bin").join(JAVA_BIN),
        ];
        let lines = paths.each_ref().map(|p| p.to_str().unwrap());
        assert_eq!(select_java_home_from_paths(lines, |_| None), Some(jdk.clone()));
        assert_eq!(select_java_home_from_paths([lines[1]], |_| None), Some(jre));
        assert_eq!(select_java_home_from_paths(["", "   "], |_| None), None);

        let prop_out = format!("Property settings:\n    java.home = {}\n", jdk_jre.display());
        let prop_home = parse_java_home_property(&prop_out);
        assert_eq!(parse_java_home_property("  java.home.extra = /wrong\n"), None);
        assert_eq!(select_java_home_from_paths([lines[0]], |_| prop_home.clone()), Some(jdk.clone()));

        let cmd = crate::JavaRun::new().java_home(&jdk).main_class("Main").command().unwrap();
        assert_eq!(cmd.get_program(), jdk.join("bin").join(JAVA_BIN).as_os_str());
        let _ = fs::remove_dir_all(&root);
    }
}
