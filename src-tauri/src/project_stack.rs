use std::collections::HashSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use serde_json::Value;

use crate::contracts::{DeclaredCommand, ProjectStack};

const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const MAX_DECLARED_SCRIPTS: usize = 32;
const MAX_FRAMEWORKS: usize = 6;
const MAX_SCRIPT_NAME_CHARS: usize = 64;

/// Strictly read-only, bounded, symlink-safe project stack and declared-command fingerprint.
/// Reads only explicit root manifest files (<= 64 KiB each), runs zero subprocesses, and
/// omits `ProjectStack` entirely (`None`) when nothing high-confidence is detected.
pub fn inspect_project_stack(repo: &Path) -> Option<ProjectStack> {
    let mut package_manager: Option<String> = None;
    let mut frameworks: Vec<String> = Vec::new();
    let mut seen_frameworks: HashSet<String> = HashSet::new();
    let mut scripts: Vec<DeclaredCommand> = Vec::new();
    let mut seen_commands: HashSet<String> = HashSet::new();
    let mut scripts_truncated = false;

    let mut push_framework = |label: &str| {
        if frameworks.len() >= MAX_FRAMEWORKS {
            return;
        }
        if seen_frameworks.insert(label.to_string()) {
            frameworks.push(label.to_string());
        }
    };

    let mut push_script = |name: String, command: String, source: &str| {
        if scripts.len() >= MAX_DECLARED_SCRIPTS {
            scripts_truncated = true;
            return;
        }
        if seen_commands.insert(command.clone()) {
            scripts.push(DeclaredCommand {
                name,
                command,
                source: source.to_string(),
            });
        }
    };

    // 1. Node / JS / TS (`package.json`)
    if let Some(raw_pkg) = read_root_manifest(repo, "package.json") {
        if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw_pkg) {
            let pm = detect_js_package_manager(repo, &map);
            package_manager = Some(pm.to_string());

            let deps = collect_json_object_keys(&map, "dependencies");
            let dev_deps = collect_json_object_keys(&map, "devDependencies");
            let has_dep = |key: &str| deps.contains(key) || dev_deps.contains(key);

            if has_dep("typescript") || root_regular_file_exists(repo, "tsconfig.json") {
                push_framework("TypeScript");
            }
            if has_dep("next") {
                push_framework("Next.js");
            } else if has_dep("nuxt") {
                push_framework("Nuxt");
            } else if has_dep("@sveltejs/kit") {
                push_framework("SvelteKit");
            } else if has_dep("astro") {
                push_framework("Astro");
            } else if has_dep("svelte") {
                push_framework("Svelte");
            } else if has_dep("vue") {
                push_framework("Vue");
            } else if has_dep("react") {
                push_framework("React");
            }

            if has_dep("vite") {
                push_framework("Vite");
            }
            if has_dep("@tauri-apps/api")
                || has_dep("@tauri-apps/cli")
                || regular_file_exists(&repo.join("src-tauri").join("tauri.conf.json"))
            {
                push_framework("Tauri");
            } else if has_dep("electron") {
                push_framework("Electron");
            }
            if has_dep("tailwindcss") {
                push_framework("Tailwind");
            }

            if let Some(Value::Object(script_map)) = map.get("scripts") {
                for (name, value) in script_map {
                    if !value.is_string() {
                        continue;
                    }
                    let Some(clean_name) = sanitize_identifier(name) else {
                        continue;
                    };
                    let command = format_js_script_command(pm, &clean_name);
                    push_script(clean_name, command, "package.json");
                }
            }
        }
    }

    // 2. Rust (`Cargo.toml` or `src-tauri/Cargo.toml`)
    if root_regular_file_exists(repo, "Cargo.toml") {
        if package_manager.is_none() {
            package_manager = Some("cargo".to_string());
        }
        push_framework("Rust");
    } else if regular_file_exists(&repo.join("src-tauri").join("Cargo.toml")) {
        push_framework("Rust");
        push_framework("Tauri");
    }

    // 3. Java / Kotlin (`pom.xml`, `build.gradle`, `build.gradle.kts`)
    if let Some(pom) = read_root_manifest(repo, "pom.xml") {
        if package_manager.is_none() {
            package_manager = Some("maven".to_string());
        }
        push_framework("Java");
        let lower = pom.to_ascii_lowercase();
        if lower.contains("spring-boot") {
            push_framework("Spring Boot");
        } else if lower.contains("quarkus") {
            push_framework("Quarkus");
        }
    } else if let Some(gradle_kts) = read_root_manifest(repo, "build.gradle.kts") {
        if package_manager.is_none() {
            package_manager = Some("gradle".to_string());
        }
        push_framework("Kotlin");
        let lower = gradle_kts.to_ascii_lowercase();
        if lower.contains("spring-boot") || lower.contains("org.springframework.boot") {
            push_framework("Spring Boot");
        }
    } else if let Some(gradle) = read_root_manifest(repo, "build.gradle") {
        if package_manager.is_none() {
            package_manager = Some("gradle".to_string());
        }
        push_framework("Java");
        let lower = gradle.to_ascii_lowercase();
        if lower.contains("spring-boot") || lower.contains("org.springframework.boot") {
            push_framework("Spring Boot");
        }
    }

    // 4. PHP (`composer.json`)
    if let Some(raw_composer) = read_root_manifest(repo, "composer.json") {
        if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&raw_composer) {
            if package_manager.is_none() {
                package_manager = Some("composer".to_string());
            }
            let req = collect_json_object_keys(&map, "require");
            if req.contains("laravel/framework") {
                push_framework("Laravel");
            } else if req.contains("symfony/framework-bundle") {
                push_framework("Symfony");
            }
            push_framework("PHP");

            if let Some(Value::Object(script_map)) = map.get("scripts") {
                for name in script_map.keys() {
                    if is_composer_lifecycle_hook(name) {
                        continue;
                    }
                    let Some(clean_name) = sanitize_identifier(name) else {
                        continue;
                    };
                    let command = format!("composer run {clean_name}");
                    push_script(clean_name, command, "composer.json");
                }
            }
        }
    }

    // 5. Python (`pyproject.toml` / `requirements.txt`)
    if let Some(pyproject) = read_root_manifest(repo, "pyproject.toml") {
        if package_manager.is_none() {
            let pm = if root_regular_file_exists(repo, "uv.lock") {
                "uv"
            } else if root_regular_file_exists(repo, "poetry.lock")
                || pyproject.contains("[tool.poetry]")
            {
                "poetry"
            } else {
                "pip"
            };
            package_manager = Some(pm.to_string());
        }
        push_framework("Python");
        let lower = pyproject.to_ascii_lowercase();
        if lower.contains("fastapi") {
            push_framework("FastAPI");
        } else if lower.contains("django") {
            push_framework("Django");
        } else if lower.contains("flask") {
            push_framework("Flask");
        }
    } else if root_regular_file_exists(repo, "requirements.txt") {
        if package_manager.is_none() {
            package_manager = Some("pip".to_string());
        }
        push_framework("Python");
    }

    // 6. Go (`go.mod`)
    if root_regular_file_exists(repo, "go.mod") {
        if package_manager.is_none() {
            package_manager = Some("go".to_string());
        }
        push_framework("Go");
    }

    // 7. Declarative task files (`justfile` / `Justfile`, `Makefile` / `GNUmakefile`)
    for just_name in ["justfile", "Justfile"] {
        if let Some(content) = read_root_manifest(repo, just_name) {
            for recipe in parse_justfile_recipes(&content) {
                let command = format!("just {recipe}");
                push_script(recipe, command, just_name);
            }
            break;
        }
    }
    for make_name in ["Makefile", "GNUmakefile"] {
        if let Some(content) = read_root_manifest(repo, make_name) {
            for target in parse_makefile_targets(&content) {
                let command = format!("make {target}");
                push_script(target, command, make_name);
            }
            break;
        }
    }

    let stack = ProjectStack {
        package_manager,
        frameworks,
        scripts,
        scripts_truncated,
    };
    if stack.is_empty() {
        None
    } else {
        Some(stack)
    }
}

fn root_regular_file_exists(repo: &Path, name: &str) -> bool {
    regular_file_exists(&repo.join(name))
}

fn regular_file_exists(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|meta| meta.file_type().is_file())
        .unwrap_or(false)
}

fn read_root_manifest(repo: &Path, name: &str) -> Option<String> {
    let path = repo.join(name);
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.file_type().is_file() || meta.len() > MAX_MANIFEST_BYTES {
        return None;
    }
    let file = File::open(&path).ok()?;
    let mut bytes = Vec::with_capacity(meta.len().min(MAX_MANIFEST_BYTES) as usize);
    file.take(MAX_MANIFEST_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_MANIFEST_BYTES {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn detect_js_package_manager(repo: &Path, pkg: &serde_json::Map<String, Value>) -> &'static str {
    if let Some(pm_spec) = pkg.get("packageManager").and_then(Value::as_str) {
        let trimmed = pm_spec.trim().to_ascii_lowercase();
        if trimmed.starts_with("pnpm@") || trimmed == "pnpm" {
            return "pnpm";
        }
        if trimmed.starts_with("yarn@") || trimmed == "yarn" {
            return "yarn";
        }
        if trimmed.starts_with("bun@") || trimmed == "bun" {
            return "bun";
        }
        if trimmed.starts_with("npm@") || trimmed == "npm" {
            return "npm";
        }
    }
    if root_regular_file_exists(repo, "pnpm-lock.yaml") {
        return "pnpm";
    }
    if root_regular_file_exists(repo, "yarn.lock") {
        return "yarn";
    }
    if root_regular_file_exists(repo, "bun.lock") || root_regular_file_exists(repo, "bun.lockb") {
        return "bun";
    }
    if root_regular_file_exists(repo, "package-lock.json") {
        return "npm";
    }
    "npm"
}

fn format_js_script_command(pm: &str, script: &str) -> String {
    match pm {
        "yarn" => format!("yarn {script}"),
        _ => format!("{pm} run {script}"),
    }
}

fn collect_json_object_keys(
    root: &serde_json::Map<String, Value>,
    field: &str,
) -> HashSet<String> {
    let Some(Value::Object(obj)) = root.get(field) else {
        return HashSet::new();
    };
    obj.keys().cloned().collect()
}

fn is_composer_lifecycle_hook(name: &str) -> bool {
    matches!(
        name,
        "pre-install-cmd"
            | "post-install-cmd"
            | "pre-update-cmd"
            | "post-update-cmd"
            | "pre-status-cmd"
            | "post-status-cmd"
            | "pre-archive-cmd"
            | "post-archive-cmd"
            | "pre-autoload-dump"
            | "post-autoload-dump"
            | "post-root-package-install"
            | "post-create-project-cmd"
            | "pre-operations-exec"
            | "pre-package-install"
            | "post-package-install"
            | "pre-package-update"
            | "post-package-update"
            | "pre-package-uninstall"
            | "post-package-uninstall"
    )
}

fn sanitize_identifier(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().count() > MAX_SCRIPT_NAME_CHARS {
        return None;
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || matches!(c, ';' | '&' | '|' | '`' | '$' | '"' | '\'' | '\\'))
    {
        return None;
    }
    Some(trimmed.to_string())
}

fn parse_makefile_targets(content: &str) -> Vec<String> {
    let mut targets = Vec::new();
    let mut seen = HashSet::new();
    for raw_line in content.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty()
            || line.starts_with('#')
            || line.starts_with('\t')
            || line.starts_with(' ')
            || line.starts_with('.')
        {
            continue;
        }
        let Some(colon_idx) = line.find(':') else {
            continue;
        };
        let rest = &line[colon_idx + 1..];
        // Skip variable assignments (`FOO := bar`, `FOO ::= bar`) and pattern rules (`%.o:`).
        if rest.starts_with('=') || rest.starts_with(":=") {
            continue;
        }
        let lhs = line[..colon_idx].trim();
        if lhs.is_empty() || lhs.contains('%') || lhs.contains('$') || lhs.contains('=') {
            continue;
        }
        for token in lhs.split_whitespace() {
            if token.starts_with('.') {
                continue;
            }
            if !token
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
            {
                continue;
            }
            if seen.insert(token.to_string()) {
                targets.push(token.to_string());
            }
        }
    }
    targets
}

fn parse_justfile_recipes(content: &str) -> Vec<String> {
    let mut recipes = Vec::new();
    let mut seen = HashSet::new();
    for raw_line in content.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty()
            || line.starts_with('#')
            || line.starts_with(' ')
            || line.starts_with('\t')
            || line.starts_with('[')
            || line.starts_with('@')
            || line.starts_with('_')
        {
            continue;
        }
        let Some(colon_idx) = line.find(':') else {
            continue;
        };
        let rest = &line[colon_idx + 1..];
        if rest.starts_with('=') {
            continue;
        }
        let head = line[..colon_idx].trim();
        let Some(name) = head.split_whitespace().next() else {
            continue;
        };
        if matches!(name, "set" | "export" | "alias" | "import" | "mod") {
            continue;
        }
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        {
            continue;
        }
        if seen.insert(name.to_string()) {
            recipes.push(name.to_string());
        }
    }
    recipes
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn detects_pnpm_react_tauri_and_scripts_from_package_json() {
        let dir = tempdir().unwrap();
        fs::write(
            dir.path().join("package.json"),
            r#"{
              "name": "demo",
              "packageManager": "pnpm@10.33.0",
              "scripts": {
                "dev": "vite",
                "typecheck": "tsc --noEmit",
                "bad;cmd": "echo nope"
              },
              "dependencies": { "react": "19.0.0", "@tauri-apps/api": "2.0.0" },
              "devDependencies": { "typescript": "5.9.0", "vite": "7.0.0" }
            }"#,
        )
        .unwrap();
        fs::create_dir_all(dir.path().join("src-tauri")).unwrap();
        fs::write(dir.path().join("src-tauri").join("Cargo.toml"), "[package]\nname=\"demo\"\n").unwrap();

        let stack = inspect_project_stack(dir.path()).expect("stack detected");
        assert_eq!(stack.package_manager.as_deref(), Some("pnpm"));
        assert!(stack.frameworks.contains(&"TypeScript".to_string()));
        assert!(stack.frameworks.contains(&"React".to_string()));
        assert!(stack.frameworks.contains(&"Vite".to_string()));
        assert!(stack.frameworks.contains(&"Tauri".to_string()));
        assert!(stack.frameworks.contains(&"Rust".to_string()));
        assert_eq!(
            stack
                .scripts
                .iter()
                .map(|s| s.command.as_str())
                .collect::<Vec<_>>(),
            vec!["pnpm run dev", "pnpm run typecheck"]
        );
    }

    #[test]
    fn detects_maven_spring_boot_without_invented_scripts() {
        let dir = tempdir().unwrap();
        fs::write(
            dir.path().join("pom.xml"),
            "<project><parent><artifactId>spring-boot-starter-parent</artifactId></parent></project>",
        )
        .unwrap();
        let stack = inspect_project_stack(dir.path()).expect("maven stack");
        assert_eq!(stack.package_manager.as_deref(), Some("maven"));
        assert_eq!(stack.frameworks, vec!["Java", "Spring Boot"]);
        assert!(stack.scripts.is_empty());
    }

    #[test]
    fn parses_makefile_and_justfile_without_variables_or_private_recipes() {
        let dir = tempdir().unwrap();
        fs::write(
            dir.path().join("Makefile"),
            ".PHONY: build test\nCC := clang\n%.o: %.c\nbuild: deps\n\t@echo hi\ntest:\n\tcargo test\n",
        )
        .unwrap();
        fs::write(
            dir.path().join("justfile"),
            "set shell := [\"bash\"]\n_private:\n\techo hidden\ncheck arg='1':\n\techo ok\n",
        )
        .unwrap();
        let stack = inspect_project_stack(dir.path()).expect("task stack");
        let cmds: Vec<&str> = stack.scripts.iter().map(|s| s.command.as_str()).collect();
        assert_eq!(cmds, vec!["just check", "make build", "make test"]);
    }

    #[test]
    fn empty_directory_returns_none_and_symlinks_are_ignored() {
        let dir = tempdir().unwrap();
        assert!(inspect_project_stack(dir.path()).is_none());

        #[cfg(unix)]
        {
            let outside = tempdir().unwrap();
            let target = outside.path().join("package.json");
            fs::write(&target, r#"{"scripts":{"test":"echo hi"}}"#).unwrap();
            std::os::unix::fs::symlink(&target, dir.path().join("package.json")).unwrap();
            assert!(inspect_project_stack(dir.path()).is_none());
        }
    }
}
