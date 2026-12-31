//! Profile and rumble-library file storage: slot loading, auto-select,
//! atomic writes, TOML read/write and listing.

use std::io::Write;
use std::path::{Path, PathBuf};

use super::{PendingProfile, MAX_PROFILE_FILE_BYTES, PROFILE_SAVE_LOCK};

pub fn profiles_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(flystation_ipc::runtime_dir)
        .join("flystation")
        .join("profiles")
}

/// Unified access to on-disk profile storage: profiles (`<root>/profiles`),
/// slot mapping (`<root>/slots.toml`) and the rumble-pattern library
/// (`<root>/rumble-patterns.toml`). All free functions below delegate to
/// this store (or to the `*_in` cores it wraps), so there is a single
/// place that knows the layout.
pub struct ProfileStore {
    root: PathBuf,
}

impl ProfileStore {
    /// Store rooted at the default config location.
    pub fn new() -> Self {
        Self {
            root: dirs::config_dir()
                .unwrap_or_else(flystation_ipc::runtime_dir)
                .join("flystation"),
        }
    }

    /// Store rooted at an explicit directory (tests).
    #[allow(dead_code)] // exercised by tests only
    pub fn with_root(root: PathBuf) -> Self {
        Self { root }
    }

    #[allow(dead_code)] // exercised by tests only
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn profiles_dir(&self) -> PathBuf {
        self.root.join("profiles")
    }

    pub fn rumble_library_path(&self) -> PathBuf {
        self.root.join("rumble-patterns.toml")
    }

    pub fn load_slot_profile(&self, slot: usize) -> Option<PendingProfile> {
        if !(1..=4).contains(&slot) {
            return None;
        }
        let dir = self.profiles_dir();
        let path = resolve_slot_path(&dir, slot)?;
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string());
        let toml = std::fs::read_to_string(&path).ok()?;
        let mut profile = input_engine::profile::Profile::parse_toml(&toml).ok()?;
        resolve_profile_rumble(&mut profile);
        profile.validate().ok()?;
        let resolved = profile.to_toml().ok()?;
        Some(PendingProfile {
            name: profile.name,
            toml: resolved,
            stem,
        })
    }

    pub fn auto_select_profile(&self, kind: &str) -> Option<PendingProfile> {
        let _guard = match PROFILE_SAVE_LOCK.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        auto_select_profile_in(&self.profiles_dir(), kind)
    }

    pub fn load_rumble_library(&self) -> input_engine::rumble::RumblePatternLibrary {
        load_rumble_library_at(&self.rumble_library_path())
    }

    pub fn save_rumble_library(
        &self,
        lib: &input_engine::rumble::RumblePatternLibrary,
    ) -> std::io::Result<()> {
        save_rumble_library_to(&self.rumble_library_path(), lib)
    }

    pub fn save_profile(&self, name: &str, toml: &str) -> std::io::Result<String> {
        let _guard = match PROFILE_SAVE_LOCK.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        save_profile_toml_in(&self.profiles_dir(), name, toml)
    }

    pub fn read_profile(&self, stem: &str) -> Result<(String, String), String> {
        read_profile_toml_in(&self.profiles_dir(), stem)
    }

    pub fn delete_profile(&self, stem: &str, active_name: Option<&str>) -> Result<(), String> {
        let (profile_name, _) = self.read_profile(stem)?;
        if active_name == Some(profile_name.as_str()) {
            return Err(format!(
                "нельзя удалить активный профиль {profile_name}: сначала примените другой"
            ));
        }
        let path = profile_file_path_in(&self.profiles_dir(), stem)
            .ok_or_else(|| format!("недопустимое имя профиля: {stem}"))?;
        std::fs::remove_file(&path).map_err(|e| format!("не удалось удалить профиль {stem}: {e}"))
    }

    pub fn list_profiles(&self) -> std::io::Result<Vec<flystation_ipc::ProfileSummary>> {
        list_profiles_in(&self.profiles_dir())
    }
}

impl Default for ProfileStore {
    fn default() -> Self {
        Self::new()
    }
}

/// Profile for slot 1..=4. Priority — explicit mapping in
/// ~/.config/flystation/slots.toml (`slot1 = "stem"` etc., audit P3:
/// the position in the list silently shifted when a profile was added).
/// Without an entry/file — fallback: position in the sorted list of *.toml
/// (backward compatibility). An invalid or missing profile
/// returns None, and the daemon keeps working.
pub fn load_slot_profile(slot: usize) -> Option<PendingProfile> {
    ProfileStore::new().load_slot_profile(slot)
}

/// Select the profile to activate for a connected device kind on session
/// start (user request 2026-12-20): the first compatible profile on disk
/// (list_profiles is sorted by stem). If none exists, create and persist a
/// basic profile (no remapped buttons) named "<device>-basic" for this kind.
/// Returns None only when kind is empty (no device connected). The returned
/// TOML has library rumble references resolved, like load_slot_profile.
pub fn auto_select_profile(kind: &str) -> Option<PendingProfile> {
    ProfileStore::new().auto_select_profile(kind)
}

/// Dir-parameterized core of `auto_select_profile` — testable with a temp dir.
pub fn auto_select_profile_in(dir: &std::path::Path, kind: &str) -> Option<PendingProfile> {
    if kind.is_empty() {
        return None;
    }
    if let Ok(summaries) = list_profiles_in(dir) {
        for s in summaries {
            if !input_engine::profile::profile_matches_connected(&s.device, kind) {
                continue;
            }
            if let Ok((name, raw)) = read_profile_toml_in(dir, &s.stem) {
                if let Ok(mut p) = input_engine::profile::Profile::parse_toml(&raw) {
                    resolve_profile_rumble(&mut p);
                    if let Ok(resolved) = p.to_toml() {
                        return Some(PendingProfile {
                            name,
                            toml: resolved,
                            stem: Some(s.stem),
                        });
                    }
                }
            }
        }
    }
    // No compatible profile on disk: create a basic one for this device kind.
    let mut profile = input_engine::profile::Profile::default_for_connected_kind(kind);
    let device = input_engine::profile::default_device_for_connected_kind(kind);
    profile.name = format!("{device}-basic");
    let toml = profile.to_toml().ok()?;
    if save_profile_toml_in(dir, &profile.name, &toml).is_err() {
        tracing::warn!(
            kind,
            "не удалось сохранить базовый профиль на диск; применяю в памяти"
        );
    }
    let stem = profile.name.clone();
    Some(PendingProfile {
        name: profile.name,
        toml,
        stem: Some(stem),
    })
}

/// Profile file for a slot: explicit slots.toml mapping, otherwise position
/// in the sorted list. Pure function of the directory — testable.
pub(crate) fn resolve_slot_path(dir: &std::path::Path, slot: usize) -> Option<PathBuf> {
    let slots_file = dir.parent()?.join("slots.toml");
    if let Ok(text) = std::fs::read_to_string(&slots_file) {
        if let Ok(table) = text.parse::<toml::Table>() {
            if let Some(stem) = table.get(&format!("slot{slot}")).and_then(|v| v.as_str()) {
                if !stem.is_empty()
                    && !stem.contains('/')
                    && !stem.contains('\\')
                    && !stem.contains("..")
                {
                    return Some(dir.join(format!("{stem}.toml")));
                }
            }
        }
    }
    let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("toml"))
        .collect();
    paths.sort();
    paths.get(slot - 1).cloned()
}

/// Atomic file write: temporary file in the same directory → fsync →
/// rename → fsync of the directory. A crash mid-write leaves the previous
/// contents, not a truncated file (audit 2026-12-10).
pub(crate) fn write_file_atomic(path: &Path, contents: &str) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "profile.toml".to_string());
    let tmp = dir.join(format!(".{file_name}.tmp-{}", std::process::id()));
    let write_result = (|| -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&tmp)?;
        f.write_all(contents.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&tmp, path)?;
        if let Ok(d) = std::fs::File::open(dir) {
            let _ = d.sync_all();
        }
        Ok(())
    })();
    if write_result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    write_result
}

/// Save a profile TOML into the profiles directory. If a file with this
/// profile name already exists, it is overwritten; otherwise `<name>.toml`
/// is created (invalid characters in the file name are replaced with `-`).
/// The write is atomic and serialized across IPC threads (audit 2026-12-10).
pub(crate) fn save_profile_toml(name: &str, toml: &str) -> std::io::Result<String> {
    ProfileStore::new().save_profile(name, toml)
}

pub(crate) fn save_profile_toml_in(
    dir: &std::path::Path,
    name: &str,
    toml: &str,
) -> std::io::Result<String> {
    std::fs::create_dir_all(dir)?;
    let mut target: Option<PathBuf> = None;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                continue;
            }
            if std::fs::metadata(&path)
                .map(|m| m.len() > MAX_PROFILE_FILE_BYTES)
                .unwrap_or(false)
            {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(&path) {
                if let Ok(p) = input_engine::profile::Profile::from_toml(&text) {
                    if p.name == name {
                        target = Some(path);
                        break;
                    }
                }
            }
        }
    }
    let (path, reserved) = match target {
        Some(path) => (path, false),
        None => (
            reserve_unique_profile_path(dir, &sanitize_profile_stem(name))?,
            true,
        ),
    };
    let write_result = write_file_atomic(&path, toml);
    if write_result.is_err() && reserved {
        // The placeholder was created by reserve_unique_profile_path and the
        // atomic write did not replace it. Remove only an untouched empty
        // placeholder; a non-empty file means the rename already happened.
        if std::fs::metadata(&path)
            .map(|m| m.len() == 0)
            .unwrap_or(false)
        {
            let _ = std::fs::remove_file(&path);
        }
    }
    write_result?;
    Ok(path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(name)
        .to_string())
}

fn sanitize_profile_stem(name: &str) -> String {
    let stem: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    if stem.is_empty() {
        "-".to_string()
    } else {
        stem
    }
}

fn reserve_unique_profile_path(dir: &Path, stem: &str) -> std::io::Result<PathBuf> {
    let mut suffix: u32 = 1;
    loop {
        let candidate_stem = if suffix == 1 {
            stem.to_string()
        } else {
            format!("{stem}-{suffix}")
        };
        let candidate = dir.join(format!("{candidate_stem}.toml"));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate)
        {
            Ok(_) => return Ok(candidate),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                suffix += 1;
            }
            Err(e) => return Err(e),
        }
    }
}

/// Global rumble pattern library (rumble patterns feature, stage 2).
/// File `~/.config/flystation/rumble-patterns.toml`; profiles reference
/// patterns by name, the daemon resolves references on apply.
/// Wall-clock milliseconds (cross-platform) — the base time of the preview player.
pub(crate) fn wall_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn rumble_library_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(flystation_ipc::runtime_dir)
        .join("flystation")
        .join("rumble-patterns.toml")
}

/// Reads the library; a missing/invalid file → the bundled defaults
/// (the daemon keeps working, as with profiles). Bundled defaults are
/// seeded ONCE per name (user request 2026-12-19): patterns the user
/// deleted or replaced are never resurrected — the `seeded` marker list
/// in the library file tracks what was already offered.
pub(crate) fn load_rumble_library() -> input_engine::rumble::RumblePatternLibrary {
    ProfileStore::new().load_rumble_library()
}

/// Path-parameterized load (testable). The merge happens in memory; it is
/// persisted on the next save (a Save/Delete request), so an untouched
/// library file is not rewritten just by reading it.
pub(crate) fn load_rumble_library_at(
    path: &std::path::Path,
) -> input_engine::rumble::RumblePatternLibrary {
    match load_rumble_library_at_result(path) {
        Ok(lib) => lib,
        Err(e) => {
            tracing::warn!(path = %path.display(), error = %e, "rumble library unreadable; using bundled defaults (file left untouched)");
            input_engine::rumble::RumblePatternLibrary::default()
        }
    }
}

/// Strict load for mutation paths: a missing file is an empty library,
/// but a present-but-unparseable file is an error — callers must not
/// overwrite it with defaults and silently lose user patterns.
pub(crate) fn load_rumble_library_at_result(
    path: &std::path::Path,
) -> Result<input_engine::rumble::RumblePatternLibrary, String> {
    let mut lib: input_engine::rumble::RumblePatternLibrary = match std::fs::read_to_string(path) {
        Ok(text) => toml::from_str(&text).map_err(|e| {
            format!(
                "не удалось разобрать библиотеку паттернов {}: {e}",
                path.display()
            )
        })?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            input_engine::rumble::RumblePatternLibrary::default()
        }
        Err(e) => {
            return Err(format!(
                "не удалось прочитать библиотеку паттернов {}: {e}",
                path.display()
            ))
        }
    };
    lib.merge_bundled_defaults();
    Ok(lib)
}

pub(crate) fn save_rumble_library(
    lib: &input_engine::rumble::RumblePatternLibrary,
) -> std::io::Result<()> {
    ProfileStore::new().save_rumble_library(lib)
}

/// Path-parameterized save (testable): atomic write, parent dirs created.
pub(crate) fn save_rumble_library_to(
    path: &std::path::Path,
    lib: &input_engine::rumble::RumblePatternLibrary,
) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = toml::to_string(lib)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    write_file_atomic(path, &text)
}

/// Resolves `Layer.rumble` references to patterns: definitions embedded in
/// the profile override library ones by name, missing ones are taken from
/// the global library. Called before validate when applying/saving
/// a profile. A pattern found neither in the profile nor in the library stays
/// unresolved — validate will return a "pattern not found" error.
pub fn resolve_profile_rumble(profile: &mut input_engine::profile::Profile) {
    let lib = load_rumble_library();
    resolve_profile_rumble_with(profile, &lib);
}

/// Pure part of resolution: injects library patterns for `Layer.rumble`
/// references not defined in the profile itself (embedded ones override).
pub fn resolve_profile_rumble_with(
    profile: &mut input_engine::profile::Profile,
    lib: &input_engine::rumble::RumblePatternLibrary,
) {
    profile.resolve_rumble_library(&lib.patterns);
}

/// Profile file path by stem from ListProfiles. The stem comes from
/// the client, so path separators and `..` are forbidden: the file always
/// stays inside the profiles directory.
pub(crate) fn profile_file_path_in(dir: &std::path::Path, stem: &str) -> Option<PathBuf> {
    if stem.is_empty() || stem.contains('/') || stem.contains('\\') || stem.contains("..") {
        return None;
    }
    Some(dir.join(format!("{stem}.toml")))
}

/// Read and validate a profile by stem; returns the profile name
/// from its TOML and the TOML text itself.
pub(crate) fn read_profile_toml(stem: &str) -> Result<(String, String), String> {
    read_profile_toml_in(&profiles_dir(), stem)
}

pub(crate) fn read_profile_toml_in(
    dir: &std::path::Path,
    stem: &str,
) -> Result<(String, String), String> {
    let path = profile_file_path_in(dir, stem)
        .ok_or_else(|| format!("недопустимое имя профиля: {stem}"))?;
    let meta = std::fs::metadata(&path)
        .map_err(|e| format!("не удалось прочитать профиль {stem}: {e}"))?;
    if meta.len() > MAX_PROFILE_FILE_BYTES {
        return Err(format!(
            "профиль {stem} слишком большой ({} байт, лимит {MAX_PROFILE_FILE_BYTES})",
            meta.len()
        ));
    }
    let toml = std::fs::read_to_string(&path)
        .map_err(|e| format!("не удалось прочитать профиль {stem}: {e}"))?;
    let mut profile = input_engine::profile::Profile::parse_toml(&toml)
        .map_err(|e| format!("неверный профиль {stem}: {e}"))?;
    resolve_profile_rumble(&mut profile);
    profile.validate()?;
    Ok((profile.name, toml))
}

/// Delete a profile file by stem. The active profile cannot be deleted:
/// apply another one first.
pub(crate) fn delete_profile_toml(stem: &str, active_name: Option<&str>) -> Result<(), String> {
    ProfileStore::new().delete_profile(stem, active_name)
}

pub(crate) fn list_profiles() -> std::io::Result<Vec<flystation_ipc::ProfileSummary>> {
    ProfileStore::new().list_profiles()
}

pub(crate) fn list_profiles_in(
    dir: &std::path::Path,
) -> std::io::Result<Vec<flystation_ipc::ProfileSummary>> {
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut summaries = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) == Some("toml") {
            if std::fs::metadata(&path)
                .map(|m| m.len() > MAX_PROFILE_FILE_BYTES)
                .unwrap_or(false)
            {
                continue;
            }
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                let (name, device) = std::fs::read_to_string(&path)
                    .ok()
                    .and_then(|text| input_engine::profile::Profile::from_toml(&text).ok())
                    .map(|p| (p.name, p.device))
                    .unwrap_or_else(|| (stem.to_string(), String::new()));
                summaries.push(flystation_ipc::ProfileSummary {
                    stem: stem.to_string(),
                    name,
                    device,
                });
            }
        }
    }
    summaries.sort_by(|a, b| a.stem.cmp(&b.stem));
    Ok(summaries)
}
