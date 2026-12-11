use chrono::Local;
use std::process::Command;
use std::{
    collections::HashSet,
    env, fs, io,
    path::{Path, PathBuf},
};
use walkdir::DirEntry;

use crate::core::config::Config;
use crate::expand_tilde;

pub enum ProfileAction {
    Backup,
    Update,
    Preview,
}

pub fn proceed(
    profile_name: String,
    modules: Vec<String>,
    verbose: bool,
    action: ProfileAction,
    config: Config,
) -> io::Result<()> {
    let home_dir = env::var("HOME").expect("HOME not set");
    let config_dir = Path::new(&home_dir).join(".config");
    let ignored_files = HashSet::from_iter(["wallpaper.png", "script.sh"]);
    let base = Path::new(&config.profiles_path).join(profile_name);

    match action {
        ProfileAction::Update => {
            let mut expected: HashSet<PathBuf> = HashSet::new();

            for module in modules {
                if verbose {
                    println!("Updating for module {module}");
                }

                let module_path = base.join(module);
                ensure_exists(module_path.clone())?;

                expected.extend(update_from_dir(
                    &module_path,
                    config_dir.clone(),
                    ignored_files.clone(),
                    verbose,
                )?);
            }

            // Only reached if every module linked successfully
            remove_orphans(
                &config_dir,
                Path::new(&config.profiles_path),
                &expected,
                verbose,
            );

            for script in config.global_scripts {
                match execute_script(script, &base.to_string_lossy(), verbose) {
                    Ok(s) => {
                        if verbose {
                            println!("{s}");
                        }
                    }
                    Err(e) => {
                        eprintln!("Failed to execute global script: {e}");
                        continue;
                    }
                }
            }

            for script in config.per_profile_scripts {
                let script = format!("{}/{script}", base.to_string_lossy());
                match execute_script(script, &base.to_string_lossy(), verbose) {
                    Ok(s) => {
                        if verbose {
                            println!("{s}");
                        }
                    }
                    Err(e) => {
                        eprintln!("Failed to execute profile script: {e}");
                        continue;
                    }
                }
            }
        }

        ProfileAction::Backup => {
            for module in modules {
                if verbose {
                    println!("Backing up for module {module}");
                }

                let module_path = base.join(module);
                ensure_exists(module_path.clone())?;

                backup_from_dir(
                    &module_path,
                    config_dir.clone(),
                    ignored_files.clone(),
                    verbose,
                )?;
            }
        }

        ProfileAction::Preview => {
            let mut expected: HashSet<PathBuf> = HashSet::new();

            for module in modules {
                if verbose {
                    println!("Previewing for module {module}");
                }

                let module_path = base.join(module);
                ensure_exists(module_path.clone())?;

                preview_from_dir(&module_path, config_dir.clone(), ignored_files.clone())?;

                expected.extend(
                    get_entries(&module_path, ignored_files.clone())
                        .into_iter()
                        .map(|(_, p)| config_dir.join(p)),
                );
            }

            for orphan in find_orphans(&config_dir, Path::new(&config.profiles_path), &expected) {
                println!("Would remove orphan symlink: {}", orphan.display());
            }

            for script in config.global_scripts {
                println!("Would run global executable: {script}");
                if verbose {
                    print_script_contents(&script);
                }
            }

            for script in config.per_profile_scripts {
                let script = format!("{}/{script}", base.to_string_lossy());
                println!("Would run profile executable: {script}");
                if verbose {
                    print_script_contents(&script);
                }
            }
        }
    }

    Ok(())
}

fn update_from_dir(
    dir: &Path,
    config_dir: PathBuf,
    ignored_files: HashSet<&str>,
    verbose: bool,
) -> io::Result<Vec<PathBuf>> {
    let mut created = Vec::new();

    if !dir.exists() {
        return Ok(created);
    }

    for (entry, path) in get_entries(dir, ignored_files.clone()) {
        // Skip ignored files
        if ignored_files.iter().any(|f| path.ends_with(f)) {
            continue;
        }

        let target_path = config_dir.join(&path);
        if let Some(parent) = target_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let _ = fs::remove_file(&target_path); // Remove existing file/symlink
        std::os::unix::fs::symlink(entry.path(), &target_path)?;

        if verbose {
            println!(
                "Created symlink: {} -> {}",
                entry.path().display(),
                target_path.display()
            );
        }

        created.push(target_path);
    }
    Ok(created)
}

fn backup_from_dir(
    dir: &Path,
    config_dir: PathBuf,
    ignored_files: HashSet<&str>,
    verbose: bool,
) -> io::Result<()> {
    let timestamp = Local::now().format("%Y-%m-%d_%H:%M:%S").to_string();
    let backup_dir = dirs::cache_dir()
        .unwrap_or_else(|| config_dir.join(".cache"))
        .join("dotswitch")
        .join(timestamp);

    if !dir.exists() {
        return Ok(());
    }

    if verbose {
        println!("Backing up profile in {}", backup_dir.display());
    }

    for (_, path) in get_entries(dir, ignored_files) {
        let target_path = config_dir.join(&path);
        if let Some(parent) = target_path.parent() {
            fs::create_dir_all(parent)?;
        }

        let backup_path = backup_dir.join(&path);

        if target_path.exists() {
            if let Some(parent) = backup_path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(&target_path, &backup_path)?;
            if verbose {
                println!(
                    "Backed up: {} -> {}",
                    target_path.display(),
                    backup_path.display()
                );
            }
        }
    }
    Ok(())
}

fn preview_from_dir(
    dir: &Path,
    config_dir: PathBuf,
    ignored_files: HashSet<&str>,
) -> io::Result<()> {
    if !dir.exists() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("Directory {:?} does not exist", dir),
        ));
    }

    for (entry, path) in get_entries(dir, ignored_files) {
        let target_path = config_dir.join(&path);

        if target_path.exists() {
            println!(
                "Would create symlink: {} -> {}",
                entry.path().display(),
                target_path.display()
            );
        }
    }
    Ok(())
}

fn get_entries(dir: &Path, ignored_files: HashSet<&str>) -> Vec<(DirEntry, PathBuf)> {
    let walker = walkdir::WalkDir::new(dir)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| fs::metadata(e.path()).map(|m| m.is_file()).unwrap_or(false));

    walker
        .filter_map(|entry| {
            let relative_path = entry.path().strip_prefix(dir).ok()?;

            if ignored_files.contains(relative_path.to_str()?) {
                None
            } else {
                Some((entry.clone(), relative_path.to_path_buf()))
            }
        })
        .collect()
}

fn ensure_exists(module_path: PathBuf) -> io::Result<()> {
    if !module_path.exists() {
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "module directory '{}' does not exist",
                module_path.to_string_lossy()
            ),
        ))
    } else {
        Ok(())
    }
}

fn execute_script(script: String, profile_path: &str, _verbose: bool) -> Result<String, String> {
    let script = match expand_tilde(script.as_str()) {
        Ok(s) => s,
        Err(e) => {
            return Err(e.to_string());
        }
    };

    // if verbose {
    //     print_script_contents(&script);
    // }

    let status = match Command::new(&script)
        .env("profile_path", profile_path)
        .status()
    {
        Ok(s) => s,
        Err(e) => {
            return Err(e.to_string());
        }
    };

    if status.success() {
        Ok(format!("Executed script {}", &script))
    } else {
        Err(format!("script exited with status: {}", status))
    }
}

/// Symlinks under `config_dir` that point into `profiles_path` but were not
/// created by the current switch. Real files are never touched.
fn find_orphans(
    config_dir: &Path,
    profiles_path: &Path,
    expected: &HashSet<PathBuf>,
) -> Vec<PathBuf> {
    walkdir::WalkDir::new(config_dir) // does not follow symlinks by default
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.path_is_symlink())
        .map(|e| e.into_path())
        .filter(|p| !expected.contains(p))
        .filter(|p| matches!(fs::read_link(p), Ok(t) if t.starts_with(profiles_path)))
        // dotswitch only links files, so a symlinked directory was made by hand
        .filter(|p| !fs::metadata(p).map(|m| m.is_dir()).unwrap_or(false))
        .collect()
}

fn remove_orphans(
    config_dir: &Path,
    profiles_path: &Path,
    expected: &HashSet<PathBuf>,
    verbose: bool,
) {
    for orphan in find_orphans(config_dir, profiles_path, expected) {
        match fs::remove_file(&orphan) {
            Ok(()) => {
                if verbose {
                    println!("Removed orphan symlink: {}", orphan.display());
                }
                // Prune parent directories that are now empty (remove_dir fails on non-empty ones)
                let mut parent = orphan.parent();
                while let Some(dir) = parent {
                    if dir == config_dir || fs::remove_dir(dir).is_err() {
                        break;
                    }
                    parent = dir.parent();
                }
            }
            Err(e) => eprintln!("Failed to remove {}: {e}", orphan.display()),
        }
    }
}

fn print_script_contents(script: &str) {
    let path = match expand_tilde(script) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Could not expand script path {script}: {e}");
            return;
        }
    };

    match fs::read_to_string(&path) {
        Ok(content) => {
            println!("----- {path} -----");
            println!("{}", content.trim_end());
            println!("----- end {path} -----");
        }
        Err(e) => eprintln!("Could not read contents of {path}: {e}"),
    }
}
