use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LauncherKind {
    Official,
    Pcl2,
    Hmcl,
    Prism,
}

impl LauncherKind {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Official => "官方启动器",
            Self::Pcl2 => "PCL2",
            Self::Hmcl => "HMCL",
            Self::Prism => "Prism Launcher",
        }
    }
}

#[derive(Clone, Debug)]
pub struct LauncherInstall {
    pub kind: LauncherKind,
    pub path: PathBuf,
    pub game_dirs: Vec<PathBuf>,
}

pub fn detect_launchers() -> Vec<LauncherInstall> {
    let mut installs = Vec::new();
    let roaming = env::var_os("APPDATA").map(PathBuf::from);
    let local = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let home = env::var_os("USERPROFILE").map(PathBuf::from);
    let program_files_x86 = env::var_os("ProgramFiles(x86)").map(PathBuf::from);

    if let Some(roaming) = &roaming {
        let minecraft = roaming.join(".minecraft");
        let profiles = minecraft.join("launcher_profiles.json");
        let microsoft_store = local
            .as_ref()
            .map(|local| local.join("Packages/Microsoft.4297127D64EC6_8wekyb3d8bbwe"));
        let official_exe = program_files_x86
            .as_ref()
            .map(|root| root.join("Minecraft Launcher/MinecraftLauncher.exe"))
            .filter(|path| path.is_file())
            .or_else(|| {
                local
                    .as_ref()
                    .map(|root| root.join("Programs/Minecraft Launcher/MinecraftLauncher.exe"))
                    .filter(|path| path.is_file())
            });
        if profiles.is_file()
            || microsoft_store.as_ref().is_some_and(|path| path.exists())
            || official_exe.is_some()
        {
            installs.push(LauncherInstall {
                kind: LauncherKind::Official,
                path: official_exe
                    .or_else(|| profiles.is_file().then_some(profiles))
                    .or(microsoft_store.filter(|path| path.exists()))
                    .unwrap_or_else(|| minecraft.clone()),
                game_dirs: existing_dirs([minecraft]),
            });
        }

        let pcl = roaming.join("PCL");
        let pcl2 = roaming.join("PCL2");
        if pcl.is_dir() || pcl2.is_dir() {
            let path = if pcl2.is_dir() { pcl2 } else { pcl };
            let mut game_dirs = find_game_dirs_in_text_files(&path, &["json", "ini", "cfg"]);
            game_dirs.extend(existing_dirs([roaming.join(".minecraft")]));
            installs.push(LauncherInstall {
                kind: LauncherKind::Pcl2,
                path,
                game_dirs: dedup_dirs(game_dirs),
            });
        }

        let hmcl = [roaming.join("HMCL"), roaming.join(".hmcl")]
            .into_iter()
            .find(|path| path.is_dir())
            .unwrap_or_else(|| roaming.join("HMCL"));
        if hmcl.is_dir() {
            let mut game_dirs = find_game_dirs_in_text_files(&hmcl, &["json", "yml", "yaml"]);
            game_dirs.extend(existing_dirs([
                hmcl.join(".minecraft"),
                roaming.join(".minecraft"),
            ]));
            installs.push(LauncherInstall {
                kind: LauncherKind::Hmcl,
                path: hmcl,
                game_dirs: dedup_dirs(game_dirs),
            });
        }

        for prism in [roaming.join("PrismLauncher"), roaming.join("prismlauncher")] {
            if prism.is_dir() {
                installs.push(LauncherInstall {
                    kind: LauncherKind::Prism,
                    path: prism.clone(),
                    game_dirs: prism_game_dirs(&prism),
                });
                break;
            }
        }
    }

    if let Some(home) = &home {
        for root in [home.join("Desktop"), home.join("Downloads")] {
            find_portable_launchers(&root, &mut installs);
        }
    }

    installs
}

pub fn minecraft_game_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<_> = detect_launchers()
        .into_iter()
        .flat_map(|launcher| launcher.game_dirs)
        .collect();
    if let Some(appdata) = env::var_os("APPDATA") {
        dirs.push(PathBuf::from(appdata).join(".minecraft"));
    }
    dedup_dirs(dirs)
}

fn prism_game_dirs(root: &Path) -> Vec<PathBuf> {
    let instances = root.join("instances");
    let mut dirs = Vec::new();
    if let Ok(entries) = fs::read_dir(instances) {
        for entry in entries.flatten() {
            let minecraft = entry.path().join(".minecraft");
            if minecraft.is_dir() {
                dirs.push(minecraft);
            }
        }
    }
    dedup_dirs(dirs)
}

fn find_portable_launchers(root: &Path, output: &mut Vec<LauncherInstall>) {
    if !root.is_dir() {
        return;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let kind = if name.starts_with("pcl") && name.ends_with(".exe") {
            Some(LauncherKind::Pcl2)
        } else if name.starts_with("hmcl") && name.ends_with(".jar") {
            Some(LauncherKind::Hmcl)
        } else if name == "prismlauncher.exe" {
            Some(LauncherKind::Prism)
        } else {
            None
        };
        if let Some(kind) = kind {
            let parent = path.parent().unwrap_or(root);
            let game_dirs = if kind == LauncherKind::Prism {
                prism_game_dirs(parent)
            } else {
                existing_dirs([parent.join(".minecraft")])
            };
            output.push(LauncherInstall {
                kind,
                path,
                game_dirs,
            });
        }
    }
}

fn find_game_dirs_in_text_files(root: &Path, extensions: &[&str]) -> Vec<PathBuf> {
    let mut output = Vec::new();
    let Ok(entries) = fs::read_dir(root) else {
        return output;
    };
    for entry in entries.flatten().take(64) {
        let path = entry.path();
        if !path.is_file()
            || !extensions.contains(
                &path
                    .extension()
                    .and_then(|value| value.to_str())
                    .unwrap_or_default(),
            )
        {
            continue;
        }
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        for candidate in path_candidates(&text) {
            output.extend(game_dirs_near(&candidate));
        }
    }
    dedup_dirs(output)
}

fn path_candidates(text: &str) -> Vec<PathBuf> {
    let normalized = text.replace("\\\\", "\\").replace("\\/", "/");
    normalized
        .split(['\"', '\'', '\n', '\r', ',', ';'])
        .map(str::trim)
        .filter(|value| value.len() > 3)
        .map(|value| {
            value.trim_matches(|character| matches!(character, '[' | ']' | '{' | '}' | ' '))
        })
        .filter(|value| value.contains(":\\") || value.starts_with("\\\\"))
        .map(PathBuf::from)
        .collect()
}

fn game_dirs_near(path: &Path) -> Vec<PathBuf> {
    let mut output = Vec::new();
    let start = if path.is_file() {
        path.parent().unwrap_or(path)
    } else {
        path
    };
    for ancestor in start.ancestors().take(6) {
        if looks_like_game_dir(ancestor) {
            output.push(ancestor.to_path_buf());
        }
        let minecraft = ancestor.join(".minecraft");
        if looks_like_game_dir(&minecraft) {
            output.push(minecraft);
        }
    }
    dedup_dirs(output)
}
fn looks_like_game_dir(path: &Path) -> bool {
    path.is_dir()
        && (path.join("logs").is_dir()
            || path.join("versions").is_dir()
            || path.file_name().is_some_and(|name| name == ".minecraft"))
}

fn existing_dirs<const N: usize>(paths: [PathBuf; N]) -> Vec<PathBuf> {
    paths.into_iter().filter(|path| path.is_dir()).collect()
}

fn dedup_dirs(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = BTreeSet::new();
    paths
        .into_iter()
        .filter(|path| path.is_dir())
        .filter(|path| seen.insert(path.to_string_lossy().to_ascii_lowercase()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_windows_paths() {
        let paths = path_candidates(r#"{"gameDir":"D:\\Games\\Minecraft\\.minecraft"}"#);
        assert_eq!(paths, [PathBuf::from(r"D:\Games\Minecraft\.minecraft")]);
    }
}
