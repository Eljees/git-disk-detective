//! Apparent-size inventory of an explicitly scoped, conventional Git directory.
//! This scanner never opens object contents, writes, or follows static symlinks.
//! It expects a local, quiescent repository; it is not a concurrent filesystem snapshot.
use crate::types::{Repository, Storage};
use std::ffi::OsStr;
use std::fs::{self, Metadata};
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

const MAX_ENTRIES: usize = 100_000;
const MAX_DEPTH: usize = 32;

fn read_metadata(path: &Path) -> Result<Metadata, String> {
    let data = fs::symlink_metadata(path).map_err(|_| "could not read repository metadata")?;
    if data.file_type().is_symlink() {
        return Err("symlink in repository path or Git metadata is unsupported".into());
    }
    Ok(data)
}

fn physical_input(path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty() {
        return Err("an explicit repository path is required".into());
    }
    let combined = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()
            .map_err(|_| "could not determine working directory")?
            .join(path)
    };
    let mut checked = PathBuf::new();
    for part in combined.components() {
        match part {
            Component::Prefix(_) | Component::RootDir => checked.push(part.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !checked.pop() || !checked.has_root() {
                    return Err("repository path escapes its filesystem root".into());
                }
            }
            Component::Normal(name) => {
                checked.push(name);
                if !read_metadata(&checked)?.is_dir() {
                    return Err("repository path is not a directory".into());
                }
            }
        }
    }
    Ok(checked)
}

fn discover_git_dir(path: &Path) -> Result<PathBuf, String> {
    let path = physical_input(path)?;
    let child = path.join(".git");
    let git_dir = match fs::symlink_metadata(&child) {
        Ok(metadata) if metadata.is_dir() => child,
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err("symlinked .git directory is unsupported".into());
        }
        Ok(_) => return Err(".git pointer files and linked worktrees are unsupported".into()),
        Err(error) if error.kind() == ErrorKind::NotFound => path,
        Err(_) => return Err("could not inspect .git metadata".into()),
    };
    if !read_metadata(&git_dir.join("HEAD"))?.is_file() {
        return Err("expected a conventional Git directory with a regular HEAD".into());
    }
    for folder in ["objects", "refs"] {
        if !read_metadata(&git_dir.join(folder))?.is_dir() {
            return Err("expected conventional Git objects and refs directories".into());
        }
    }
    Ok(git_dir)
}

#[derive(Debug, PartialEq, Eq)]
enum Category {
    Loose,
    Pack,
    Index,
    Temporary,
    Lfs,
    Reflog,
    Other,
}

fn lower_hex(text: &str, lengths: &[usize]) -> bool {
    lengths.contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn pack_oid(name: &str, suffix: &str) -> bool {
    name.strip_prefix("pack-")
        .and_then(|name| name.strip_suffix(suffix))
        .is_some_and(|oid| lower_hex(oid, &[40, 64]))
}

fn classify(relative: &Path) -> Category {
    let mut parts = relative.iter();
    match parts.next().and_then(OsStr::to_str) {
        Some("objects") => {
            let second = parts.next().and_then(OsStr::to_str);
            let third = parts.next().and_then(OsStr::to_str);
            let tail = relative
                .file_name()
                .and_then(OsStr::to_str)
                .unwrap_or_default();
            if second == Some("info") {
                return Category::Other;
            }
            if tail.starts_with("tmp") || tail.ends_with(".tmp") {
                return Category::Temporary;
            }
            if let (Some(fanout), Some(file), None) = (second, third, parts.next()) {
                if lower_hex(fanout, &[2]) && lower_hex(file, &[38, 62]) {
                    return Category::Loose;
                }
                if fanout == "pack" && pack_oid(file, ".pack") {
                    return Category::Pack;
                }
                if fanout == "pack" && pack_oid(file, ".idx") {
                    return Category::Index;
                }
            }
            Category::Other
        }
        Some("lfs") if parts.next() == Some(OsStr::new("objects")) && parts.next().is_some() => {
            Category::Lfs
        }
        Some("logs") if parts.next().is_some() => Category::Reflog,
        _ => Category::Other,
    }
}

fn reject_indirection(relative: &Path) -> Result<(), String> {
    if relative == Path::new("commondir") {
        return Err("linked Git common directories are unsupported".into());
    }
    if relative == Path::new("objects/info/alternates")
        || relative == Path::new("objects/info/http-alternates")
    {
        return Err("alternate Git object stores are unsupported".into());
    }
    if relative.parent() == Some(Path::new("objects/pack"))
        && relative.extension() == Some(OsStr::new("promisor"))
    {
        return Err("promisor object packs are unsupported".into());
    }
    Ok(())
}

fn add(target: &mut u64, amount: u64) -> Result<(), String> {
    *target = target
        .checked_add(amount)
        .ok_or("repository byte count overflow")?;
    Ok(())
}

fn inventory(git_dir: &Path) -> Result<Storage, String> {
    let mut storage = Storage::default();
    let mut entries = 0usize;
    let mut pending = vec![(PathBuf::new(), 0usize)];
    while let Some((relative_dir, depth)) = pending.pop() {
        for item in fs::read_dir(git_dir.join(&relative_dir))
            .map_err(|_| "could not list Git metadata directory")?
        {
            let item = item.map_err(|_| "could not list Git metadata item")?;
            entries += 1;
            if entries > MAX_ENTRIES {
                return Err("Git metadata entry limit exceeded".into());
            }
            let relative = relative_dir.join(item.file_name());
            reject_indirection(&relative)?;
            let metadata = read_metadata(&item.path())?;
            if metadata.is_dir() {
                if depth >= MAX_DEPTH {
                    return Err("Git metadata directory depth limit exceeded".into());
                }
                pending.push((relative, depth + 1));
                continue;
            }
            if !metadata.is_file() {
                return Err("special files in Git metadata are unsupported".into());
            }
            add(&mut storage.file_count, 1)?;
            let counter = match classify(&relative) {
                Category::Loose => &mut storage.loose_object_bytes,
                Category::Pack => &mut storage.pack_bytes,
                Category::Index => &mut storage.pack_index_bytes,
                Category::Temporary => &mut storage.temporary_bytes,
                Category::Lfs => &mut storage.lfs_bytes,
                Category::Reflog => &mut storage.reflog_bytes,
                Category::Other => &mut storage.other_bytes,
            };
            add(counter, metadata.len())?;
        }
    }
    Ok(storage)
}

pub fn scan(path: &Path) -> Result<Repository, String> {
    let git_dir = discover_git_dir(path)?;
    let storage = inventory(&git_dir)?;
    Ok(Repository { git_dir, storage })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(path: &str) -> Category {
        classify(Path::new(path))
    }

    #[test]
    fn sha1_loose_name_requires_two_hex_fanout_digits_and_38_hex_tail() {
        let path = format!("objects/0a/{}", "c".repeat(38));
        assert_eq!(c(&path), Category::Loose);
        assert_eq!(c(&path.replace("0a", "0g")), Category::Other);
        assert_eq!(c(&path.replace("0a", "0A")), Category::Other);
    }

    #[test]
    fn sha256_loose_name_accepts_exactly_62_hex_tail() {
        assert_eq!(
            c(&format!("objects/0a/{}", "1".repeat(62))),
            Category::Loose
        );
        assert_eq!(
            c(&format!("objects/0a/{}", "1".repeat(63))),
            Category::Other
        );
    }

    #[test]
    fn loose_names_cannot_be_nested_more_deeply_or_be_on_object_root() {
        assert_eq!(
            c(&format!("objects/00/{}/extra", "a".repeat(38))),
            Category::Other
        );
        assert_eq!(c(&format!("objects/{}", "a".repeat(40))), Category::Other);
    }

    #[test]
    fn canonical_pack_and_index_suffixes_never_count_the_same_filename() {
        let base = format!("objects/pack/pack-{}", "a".repeat(40));
        assert_eq!(c(&format!("{base}.pack")), Category::Pack);
        assert_eq!(c(&format!("{base}.idx")), Category::Index);
        assert_eq!(c(&format!("{base}.rev")), Category::Other);
        assert_eq!(c(&format!("{base}.keep")), Category::Other);
    }

    #[test]
    fn canonical_pack_name_accepts_sha256_but_not_unqualified_extension() {
        let base = format!("objects/pack/pack-{}", "1".repeat(64));
        assert_eq!(c(&format!("{base}.pack")), Category::Pack);
        assert_eq!(c("objects/pack/external.pack"), Category::Other);
        assert_eq!(c("objects/pack/pack-abc.pack"), Category::Other);
    }

    #[test]
    fn temporary_pack_names_are_not_stable_pack_files() {
        assert_eq!(c("objects/pack/tmp_pack_crash"), Category::Temporary);
        assert_eq!(c("objects/pack/tmp_pack_crash.pack"), Category::Temporary);
        assert_eq!(c("objects/pack/pack-name.idx.tmp"), Category::Temporary);
    }

    #[test]
    fn object_info_and_other_git_metadata_do_not_become_temp_category() {
        assert_eq!(c("objects/info/pack-record.tmp"), Category::Other);
        assert_eq!(c("refs/heads/tmp-branch"), Category::Other);
        assert_eq!(c("tmp_root"), Category::Other);
    }

    #[test]
    fn object_temporary_files_may_live_directly_beneath_objects_or_inside_fanout() {
        assert_eq!(c("objects/write.tmp"), Category::Temporary);
        assert_eq!(c("objects/ab/tmp_obj_x"), Category::Temporary);
        assert_eq!(c("objects/ab/ordinary-name"), Category::Other);
    }

    #[test]
    fn only_the_exact_lfs_object_subtree_is_lfs_storage() {
        assert_eq!(c("lfs/objects/ce/9c/blob"), Category::Lfs);
        assert_eq!(c("lfs/objects/ce/9c/tmp"), Category::Lfs);
        assert_eq!(c("lfs/logs/entry"), Category::Other);
        assert_eq!(c("lfs/incomplete/download"), Category::Other);
    }

    #[test]
    fn root_logs_scope_does_not_include_other_log_paths() {
        assert_eq!(c("logs/HEAD"), Category::Reflog);
        assert_eq!(c("logs/refs/heads/main"), Category::Reflog);
        assert_eq!(c("modules/sample/logs/HEAD"), Category::Other);
    }

    #[test]
    fn alternate_markers_are_unconditionally_rejected_even_before_opening() {
        assert!(reject_indirection(Path::new("objects/info/alternates")).is_err());
        assert!(reject_indirection(Path::new("objects/info/http-alternates")).is_err());
        assert!(reject_indirection(Path::new("objects/info/alternates-disabled")).is_ok());
    }

    #[test]
    fn malformed_large_apparent_totals_fail_instead_of_wrapping() {
        let mut total = u64::MAX - 2;
        assert!(add(&mut total, 3).is_err());
        assert_eq!(total, u64::MAX - 2);
    }
}
