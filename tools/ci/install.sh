#!/bin/sh
# Instala programas do CI nas versões fixadas, com a soma SHA-256 conferida, e
# mostra a pasta que entra no PATH de cada um.
#
#   tools/ci/install.sh <pasta> trunk wasm-bindgen wasm-opt >> "$GITHUB_PATH"
#
# Só Linux x86_64, o executor do CI. Somas conferidas nas páginas de release em
# 22/12/2026.
#
# As versões também estão em crates/grimorio-web/Trunk.toml, e a do wasm-bindgen
# no Cargo.toml: mudam juntas. O CI chama o trunk com `--offline`, então versão
# diferente para a montagem em vez de baixar um programa sem conferir.
set -eu

dir=${1:?uso: install.sh <pasta> <programa>...}
shift
mkdir -p "$dir"
dir=$(cd "$dir" && pwd)

fetch() { # programa, endereço, soma
	curl -sSfL --retry 3 -o "$dir/$1.tar.gz" "$2"
	echo "$3  $dir/$1.tar.gz" | sha256sum --check --quiet >&2
	mkdir -p "$dir/$1"
	tar -xzf "$dir/$1.tar.gz" -C "$dir/$1"
	rm "$dir/$1.tar.gz"
}

for tool in "$@"; do
	case $tool in
	trunk)
		fetch trunk \
			https://github.com/trunk-rs/trunk/releases/download/v0.22.2/trunk-x86_64-unknown-linux-musl.tar.gz \
			4a90216d93c553f3d8b7401fce0dee588e0fb1eb1c6a379ebac81fabe820f25b
		echo "$dir/trunk"
		;;
	wasm-bindgen) # traz também o wasm-bindgen-test-runner
		fetch wasm-bindgen \
			https://github.com/wasm-bindgen/wasm-bindgen/releases/download/0.2.130/wasm-bindgen-0.2.130-x86_64-unknown-linux-musl.tar.gz \
			9687f3bb551b9f66f37ed32a40d7913a00f7962db653054e56857bc306c3227f
		echo "$dir/wasm-bindgen/wasm-bindgen-0.2.130-x86_64-unknown-linux-musl"
		;;
	wasm-opt)
		fetch wasm-opt \
			https://github.com/WebAssembly/binaryen/releases/download/version_131/binaryen-version_131-x86_64-linux.tar.gz \
			b5bf1f0eaf17c63ee588ff7a5954dc8f6ce2c26989051c66f24dfe9ece3e46db
		echo "$dir/wasm-opt/binaryen-version_131/bin"
		;;
	tauri) # o `cargo tauri`
		fetch tauri \
			https://github.com/tauri-apps/tauri/releases/download/tauri-cli-v2.13.1/cargo-tauri-x86_64-unknown-linux-gnu.tgz \
			a7ce5f42f83c7c6d943b64497969a36d496ca7a10f5be1c4e231e4c29684a245
		echo "$dir/tauri"
		;;
	actionlint)
		fetch actionlint \
			https://github.com/rhysd/actionlint/releases/download/v1.7.12/actionlint_1.7.12_linux_amd64.tar.gz \
			8aca8db96f1b94770f1b0d72b6dddcb1ebb8123cb3712530b08cc387b349a3d8
		echo "$dir/actionlint"
		;;
	*)
		echo "install.sh: não conheço $tool" >&2
		exit 1
		;;
	esac
done
