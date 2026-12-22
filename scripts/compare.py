#!/usr/bin/env python3
"""Independent, disposable test of this read-only Git inventory's shared metrics."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile


def subprocess_text(args, directory, git_env, data=None):
    return subprocess.run(args, cwd=directory, env=git_env, input=data,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=True,
                          timeout=20).stdout.decode("utf-8").strip()


def disposable_fixture(repo):
    """Create one isolated repo from literal data; no ordinary user repo is read."""
    env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
    env.update({
        "GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull,
        "GIT_AUTHOR_NAME": "Synthetic check", "GIT_AUTHOR_EMAIL": "fixture@example.invalid",
        "GIT_COMMITTER_NAME": "Synthetic check", "GIT_COMMITTER_EMAIL": "fixture@example.invalid",
        "GIT_AUTHOR_DATE": "2026-01-01T00:00:00+00:00",
        "GIT_COMMITTER_DATE": "2026-01-01T00:00:00+00:00",
        "GIT_OPTIONAL_LOCKS": "0", "LC_ALL": "C",
    })

    def git(*args, data=None):
        return subprocess_text(["git", "-c", "core.hooksPath=" + os.devnull,
                                "-c", "core.fsmonitor=false",
                                "-c", "maintenance.auto=false",
                                "-c", "gc.auto=0", *args], repo, env, data)

    git("init", "-q", "--template=", "-b", "main", "--object-format=sha1")
    dot_git = repo / ".git"
    objects = dot_git / "objects"
    blob_bytes = {
        "shared": b"visible in both reference groups\n",
        "ordinary": b"ordinary branch only\n" * 121,
        "agent": b"checkpoint-only synthetic record\n" * 237,
        "unreferenced": b"not selected by either ref group\n" * 19,
    }
    oid = {name: git("hash-object", "-w", "--stdin", data=value)
           for name, value in blob_bytes.items()}

    def tree(*names):
        rows = "".join(f"100644 blob {oid[name]}\t{name}.txt\n" for name in sorted(names))
        return git("mktree", data=rows.encode())

    normal_tree = tree("ordinary", "shared")
    agent_tree = tree("agent", "shared")
    normal_tip = git("commit-tree", normal_tree, data=b"Synthetic ordinary branch\n")
    normal_ref = "refs/heads/main"
    agent_ref = "refs/codex/turn-diffs/checkpoints/synthetic"
    git("update-ref", normal_ref, normal_tip)
    git("update-ref", agent_ref, agent_tree)

    pack_root = objects / "pack"
    pack_token = git("pack-objects", "--window=0", str(pack_root / "pack"),
                     data=f"{oid['shared']}\n{oid['ordinary']}\n".encode())
    pack = pack_root / f"pack-{pack_token}.pack"
    index = pack_root / f"pack-{pack_token}.idx"
    # deliberately no pruning: both packed blobs have a loose duplicate
    oid_set = set(oid.values()) | {normal_tree, agent_tree, normal_tip}
    assert len(oid_set) == 7
    object_lengths = [(objects / name[:2] / name[2:]).stat().st_size for name in oid_set]
    temporary_pack = pack_root / "tmp_pack_synthetic"
    temporary_pack.write_bytes(b"NOT A PACK - synthetic temporary bytes")
    lfs = dot_git / "lfs" / "objects" / "ab" / "cd" / "synthetic"
    lfs.parent.mkdir(parents=True)
    lfs.write_bytes(b"synthetic LFS cache bytes only")
    log = dot_git / "logs" / normal_ref
    assert log.is_file(), "Non-bare Git fixture should have a branch reflog"

    def reach(*refs):
        data = "".join(f"{ref}\n" for ref in refs).encode()
        names = set(git("rev-list", "--objects", "--no-object-names", "--stdin", data=data).splitlines())
        encoded = int(git("rev-list", "--disk-usage", "--objects", "--stdin", data=data))
        return names, encoded

    agent_names, agent_bytes = reach(agent_ref)
    other_names, other_bytes = reach(normal_ref)
    union_names, union_bytes = reach(agent_ref, normal_ref)
    assert agent_names == {agent_tree, oid["shared"], oid["agent"]}
    assert other_names == {normal_tip, normal_tree, oid["shared"], oid["ordinary"]}
    assert union_names == agent_names | other_names
    assert agent_names & other_names == {oid["shared"]}
    assert oid["unreferenced"] not in union_names
    shared = agent_bytes + other_bytes - union_bytes
    assert shared > 0 and agent_bytes > shared and other_bytes > shared

    native = dict(line.split(": ", 1) for line in git("count-objects", "-v").splitlines()
                  if ": " in line)
    assert (native["count"], native["packs"], native["in-pack"], native["prune-packable"]) == (
        "7", "1", "2", "2"
    )
    count_mapping = {
        "loose_count": "count", "loose_kib": "size", "in_pack": "in-pack",
        "packs": "packs", "pack_kib": "size-pack", "prune_packable": "prune-packable",
        "garbage_count": "garbage", "garbage_kib": "size-garbage",
    }
    all_meta = [p for p in dot_git.rglob("*") if p.is_file()]
    reflog_length = sum(p.stat().st_size for p in (dot_git / "logs").rglob("*") if p.is_file())
    apparent = {
        "loose_object_bytes": sum(object_lengths),
        "pack_bytes": pack.stat().st_size,
        "pack_index_bytes": index.stat().st_size,
        "temporary_bytes": temporary_pack.stat().st_size,
        "lfs_bytes": lfs.stat().st_size,
        "reflog_bytes": reflog_length,
    }
    apparent["other_bytes"] = sum(p.stat().st_size for p in all_meta) - sum(apparent.values())
    apparent["file_count"] = len(all_meta)
    return env, {
        "counts": {key: int(native[source]) for key, source in count_mapping.items()},
        "storage": apparent,
        "reachability": {
            "agent_ref_count": 1, "other_ref_count": 1,
            "agent_reachable_bytes": agent_bytes, "other_reachable_bytes": other_bytes,
            "union_reachable_bytes": union_bytes, "shared_reachable_bytes": shared,
            "agent_exclusive_bytes": agent_bytes - shared,
        },
        "normal_root_logical_blobs": 2,
        "normal_root_logical_blob_bytes": len(blob_bytes["shared"]) + len(blob_bytes["ordinary"]),
    }


def metadata_snapshot(repo):
    root = repo / ".git"
    paths = sorted(path for path in root.rglob("*") if path.is_file())
    # Smoke check on this tiny synthetic fixture only; ignore atime (a read may change it).
    return [(str(path.relative_to(root)), path.stat().st_mtime_ns,
             hashlib.sha256(path.read_bytes()).hexdigest()) for path in paths]


def verify_report(binary, repo, env, expected):
    before = metadata_snapshot(repo)
    stdout = subprocess_text([binary, str(repo), "--output", "json"], repo, env)
    assert str(repo) not in stdout, "Report unnecessarily contains absolute fixture path"
    actual = json.loads(stdout)
    assert actual["schema_version"] == 1
    assert actual["storage"] == expected["storage"]
    assert actual["git"]["counts"] == expected["counts"]
    assert actual["git"]["reachability"] == expected["reachability"]
    assert metadata_snapshot(repo) == before
    return {
        "compared": "native Git 8 count fields, 7 reachability fields and 8 apparent-file counters",
        "counts": expected["counts"],
        "selected_apparent_bytes": expected["storage"],
        "reachability_bytes": expected["reachability"],
        "repository_file_contents_and_mtime_unchanged": True,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", nargs="?", help="built git-disk-detective executable")
    parser.add_argument("--git-sizer", type=Path, help="optional pinned git-sizer v1.6.0 binary")
    args = parser.parse_args()
    binary = str(Path(args.binary).resolve()) if args.binary else None
    sizer = str(args.git_sizer.resolve()) if args.git_sizer else None
    with tempfile.TemporaryDirectory(prefix="git-disk-comparison-") as scratch:
        repo = Path(scratch).resolve()
        env, expected = disposable_fixture(repo)
        record = verify_report(binary, repo, env, expected) if binary else {
            "compared": "native-only; no Detective binary supplied", "expected": expected,
        }
        record["git"] = subprocess_text(["git", "--version"], repo, env)
        if sizer:
            version = subprocess_text([sizer, "--version"], repo, env)
            assert re.search(r"\b1\.6\.0\b", version), version
            metrics = json.loads(subprocess_text(
                [sizer, "--json", "--json-version=2", "--no-progress", "HEAD"], repo, env
            ))
            blob_metrics = {key: value for key, value in metrics.items()
                            if "blob" in key.lower() and "unique" in key.lower()}
            assert blob_metrics["uniqueBlobCount"]["value"] == expected["normal_root_logical_blobs"]
            assert blob_metrics["uniqueBlobSize"]["value"] == expected["normal_root_logical_blob_bytes"]
            record["git_sizer"] = {
                "version": version, "scope": "HEAD logical history; not equivalent to physical inventory",
                "blob_metrics": blob_metrics,
            }
        print(json.dumps(record, indent=2))


if __name__ == "__main__":
    main()
