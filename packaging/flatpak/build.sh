#!/bin/sh
set -eu

script_dir=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
repo_root=$(CDPATH= cd -- "$script_dir/../.." && pwd)
manifest="$script_dir/io.github.lyndon0na.Mocchi.yml"

output_dir=${FLATPAK_OUTPUT_DIR:-"$script_dir/output"}
build_dir="$output_dir/build"
repo_dir="$output_dir/repo"
state_dir="$output_dir/.flatpak-builder"
runtime_repo=${FLATPAK_RUNTIME_REPO:-https://flathub.org/repo/flathub.flatpakrepo}
remote=${FLATPAK_REMOTE:-flathub}

for tool in flatpak flatpak-builder; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "缺少 $tool；请在项目 Toolbox 容器中安装后重试。" >&2
        exit 1
    fi
done

version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$repo_root/Cargo.toml" | head -n 1)
if [ -z "$version" ]; then
    echo "无法从 Cargo.toml 读取版本号。" >&2
    exit 1
fi

mkdir -p "$output_dir"

flatpak-builder \
    --force-clean \
    --user \
    --disable-rofiles-fuse \
    --default-branch=stable \
    --install-deps-from="$remote" \
    --state-dir="$state_dir" \
    --repo="$repo_dir" \
    "$build_dir" \
    "$manifest"

flatpak build-bundle \
    --runtime-repo="$runtime_repo" \
    "$repo_dir" \
    "$output_dir/mocchi-$version.flatpak" \
    io.github.lyndon0na.Mocchi \
    stable

echo "已生成 $output_dir/mocchi-$version.flatpak"
