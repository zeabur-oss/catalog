# shellcheck shell=bash
# The release workflows run before Nix is set up.
released=(. ':!.github' ':!scripts' ':!CONTRIBUTING.md' ':!renovate.json')

version_at() {
  local manifest line section=
  manifest=$(git show "$1:Cargo.toml") || return 1
  while read -r line; do
    if [[ $line == "["* ]]; then section=$line; fi
    if [[ $section == '[workspace.package]' && $line =~ ^version\ =\ \"([0-9]+\.[0-9]+\.[0-9]+)\"$ ]]; then
      echo "v${BASH_REMATCH[1]}"
      return
    fi
  done <<< "$manifest"
  echo "Invalid workspace version at $1" >&2
  return 1
}

release_changes() {
  local subject
  echo "### Changes since $1"
  echo
  # Do not notify a GitHub user for a package such as @types/bun.
  git log --format='- %s' "$1..$2" -- "${released[@]}" |
    while IFS= read -r subject; do echo "${subject//@/@<!-- -->}"; done
}
