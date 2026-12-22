#!/bin/sh
# Hermetic, disposable Git storage fixture. No clone, remote, or existing destination.
set -eu
if [ "$#" -lt 1 ] || [ "$#" -gt 2 ]; then
  printf '%s\n' 'Usage: sh fixtures/build.sh NEW_DIRECTORY [loose|packed|linked|symlinks|bare]' >&2
  exit 2
fi
mode=${2:-loose}
case "$mode" in loose|packed|linked|symlinks|bare) ;; *) echo 'Unsupported fixture layout.' >&2; exit 2 ;; esac
case "$1" in /*) absolute="$1" ;; *) absolute="$(pwd -P)/$1" ;; esac
case "$absolute" in */. | */.. | */) echo 'Use an explicit new directory name.' >&2; exit 2 ;; esac
umask 077
mkdir "$absolute"
root=$(cd "$absolute" && pwd -P)
mkdir "$root/home" "$root/empty-template"
# env -i removes inherited Git overrides, credentials and config injection.
run_git() {
  env -i PATH="$PATH" HOME="$root/home" LC_ALL=C TZ=UTC GIT_CONFIG_NOSYSTEM=1 \
    GIT_CONFIG_GLOBAL=/dev/null GIT_AUTHOR_NAME='Synthetic Fixtures' \
    GIT_AUTHOR_EMAIL='fixture@example.invalid' GIT_COMMITTER_NAME='Synthetic Fixtures' \
    GIT_COMMITTER_EMAIL='fixture@example.invalid' GIT_AUTHOR_DATE='2001-01-01T00:00:00Z' \
    GIT_COMMITTER_DATE='2001-01-01T00:00:00Z' GIT_NO_LAZY_FETCH=1 \
    git -c gc.auto=0 -c core.logAllRefUpdates=false -c core.hooksPath="$root/empty-template" \
    -c pack.threads=1 -c pack.writeReverseIndex=false "$@"
}
repo="$root/repo"
if [ "$mode" = bare ]; then
  run_git init -q --bare --object-format=sha1 --template="$root/empty-template" -b main "$repo"
  git_dir="$repo"
else
  run_git init -q --object-format=sha1 --template="$root/empty-template" -b main "$repo"
  git_dir="$repo/.git"
fi
rg() { run_git -C "$repo" "$@"; }
rg config --local core.logAllRefUpdates false
shared=$(printf 'common miniature content\n' | rg hash-object -w --stdin)
codex=$(printf 'synthetic branch-only object\n' | rg hash-object -w --stdin)
retired=$(printf 'synthetic retired branch object\n' | rg hash-object -w --stdin)
base_tree=$(printf '100644 blob %s\tshared.txt\n' "$shared" | rg mktree)
codex_tree=$(printf '100644 blob %s\tshared.txt\n100644 blob %s\tcheckpoint.txt\n' "$shared" "$codex" | rg mktree)
retired_tree=$(printf '100644 blob %s\tshared.txt\n100644 blob %s\tretired.txt\n' "$shared" "$retired" | rg mktree)
base_commit=$(printf 'Synthetic main\n' | rg commit-tree "$base_tree")
codex_commit=$(printf 'Synthetic Codex checkpoint, not created by Codex\n' | rg commit-tree "$codex_tree" -p "$base_commit")
retired_commit=$(printf 'Synthetic retired branch\n' | rg commit-tree "$retired_tree" -p "$base_commit")
rg update-ref refs/heads/main "$base_commit"
rg update-ref refs/codex/turn-diffs/synthetic "$codex_commit"
# Match the synthetic namespace exactly: this is an ordinary ref despite similar spelling.
rg update-ref refs/codex/turn-diffs-extra/synthetic "$base_commit"
rg update-ref refs/heads/synthetic-retired "$retired_commit"
rg update-ref -d refs/heads/synthetic-retired
if [ "$mode" != bare ]; then
  rg checkout -q -f main
  printf 'Not Git metadata.\n' > "$repo/untracked.txt"
fi
case "$mode" in
  packed)
    rg pack-refs --all
    rg repack -a -d -q
    ;;
  linked)
    rg worktree add -q --detach "$root/linked" main
    ;;
esac
mkdir -p "$git_dir/objects/pack" "$git_dir/lfs/objects/4a/3f"
printf 'synthetic temporary pack bytes\n' > "$git_dir/objects/pack/tmp_pack_fixture"
printf 'synthetic temporary object bytes\n' > "$git_dir/objects/fixture.tmp"
printf 'unrelated temp-looking file\n' > "$git_dir/tmp_outside_objects"
printf 'synthetic lfs content\n' > "$git_dir/lfs/objects/4a/3f/fixture"
if [ "$mode" = symlinks ]; then
  printf 'sentinel outside Git metadata, inside test area\n' > "$root/sentinel.txt"
  ln -s "$root/sentinel.txt" "$git_dir/objects/pack/fixture.tmp"
fi
{
  printf 'shared %s\nbase_tree %s\nbase_commit %s\n' "$shared" "$base_tree" "$base_commit"
  printf 'codex_blob %s\ncodex_tree %s\ncodex_commit %s\n' "$codex" "$codex_tree" "$codex_commit"
  printf 'retired_blob %s\nretired_tree %s\nretired_commit %s\n' "$retired" "$retired_tree" "$retired_commit"
} > "$root/oracle.txt"
printf '%s\n' "$repo"
