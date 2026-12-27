#!/usr/bin/env bash
# Compiles crates/genga-kernel to GPU code (PTX) for OptiX and CUDA: crates/genga-render/kernels/{optix,cuda}/*.ptx.
# Run it after every change in genga-kernel, from any folder (KINDS=optix: only that one). Needs once:
#   rustup toolchain install nightly
#   rustup +nightly target add nvptx64-nvidia-cuda
#   rustup +nightly component add llvm-bitcode-linker llvm-tools
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
[ -f "$HOME/.cargo/env" ] && source "$HOME/.cargo/env"
export CARGO_TARGET_DIR=${GENGA_KERNEL_TARGET:-$HOME/.cache/genga-target/kernel-$(basename "$root")}
kernels=${GENGA_KERNEL_OUT:-$root/crates/genga-render/kernels}
cd "$root/crates"
sum=$(find genga-kernel/src genga-kernel-gpu/src -name '*.rs' | LC_ALL=C sort | xargs cat | cksum | cut -d' ' -f1)
# cargo looks at dates only: it misses files copied with an old date, and changes of the linker script
all=$(echo "$sum ${GENGA_ONLY-} ${GENGA_LLC_FLAGS-default} ${GENGA_PTX_CPU-}" | cat - "$root/tools/ptx-link.sh" "$root/tools/genga_ptx.ll" | cksum | cut -d' ' -f1)
export CARGO_TERM_COLOR=never RUSTFLAGS="-Aunused_features -Clinker=$root/tools/ptx-link.sh --cfg=sources_$all"
cd "$root/crates/genga-kernel-gpu"
for kind in ${KINDS:-optix cuda}; do
  cargo +nightly build --release --target nvptx64-nvidia-cuda --features "$kind" 2>&1 | { grep -vE '^ *(Compiling|Finished|Blocking|Locking)' || true; }
  mkdir -p "$kernels/$kind"
  rm -f "$kernels/$kind"/*.ptx
  awk -v dir="$kernels/$kind" '/^\/\/ program /{ f = dir "/" $3 ".ptx"; next } { print > f }' "$CARGO_TARGET_DIR/nvptx64-nvidia-cuda/release/genga_kernel_gpu.ptx"
  (cd "$kernels" && wc -c "$kind"/*.ptx)
done
# a test in genga-render compares this with the sources
echo "$sum" > "$kernels/sources.cksum"
