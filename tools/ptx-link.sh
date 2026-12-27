#!/usr/bin/env bash
# Used by build-kernel.sh as the "linker" for the GPU target: joins the bitcode, optimizes it and writes
# PTX. Does the same as rustc's llvm-bitcode-linker, plus options for speed that rustc has no switch for:
# fused multiply-add, and fast division and square root (good to 1 or 2 units in the last place).
# Without --strip-debug the PTX is marked as "debug" and the driver does not optimize it at all.
set -euo pipefail
bin=$(rustc +nightly --print sysroot)/lib/rustlib/$(rustc +nightly -vV | sed -n 's/^host: //p')/bin
files=() exports=() out=
while [ $# -gt 0 ]; do
  case $1 in
    --export-symbol) exports+=("$2"); shift ;;
    -o) out=$2; shift ;;
    -L | --target | --target-cpu) shift ;;
    -*) ;;
    *) files+=("$1") ;;
  esac
  shift
done
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
parts=()
for f in "${files[@]}"; do
  case $f in
    *.rlib) # an archive with one file that is not bitcode
      d=$tmp/$(basename "$f"); mkdir "$d"
      "$bin/llvm-ar" x --output="$d" "$f"
      parts+=("$d"/*.o) ;;
    *) parts+=("$f") ;;
  esac
done
"$bin/llvm-link" "${parts[@]}" "$(dirname "$0")/genga_ptx.ll" -o "$out.linked.bc"
# One file per GPU program: each is compiled by the driver when it is first needed.
one() {
  local name=$1 keep=GENGA_LAUNCH_SIZE,genga_launch,$1
  "$bin/opt" -S --strip-debug --internalize-public-api-list="$keep" --passes='internalize,globaldce,default<O3>' "$out.linked.bc" -o "$tmp/$name.o3.ll"
  # Every address that the big functions read from memory is one of the card's memory. The compiler
  # cannot know that and would use instructions that work for any kind of memory.
  awk '/^define/ { big = /@__raygen__|run_apart/ }
    big && /^  %[^ ]+ = load ptr, ptr / { v = $1; n = "%card" NR; sub(/^  %[^ ]+/, "  " n); print
      print "  " n ".g = addrspacecast ptr " n " to ptr addrspace(1)"; print "  " v " = addrspacecast ptr addrspace(1) " n ".g to ptr"; next }
    { print }' "$tmp/$name.o3.ll" > "$tmp/$name.ll"
  "$bin/llc" -O3 -march=nvptx64 -mcpu=${GENGA_PTX_CPU:-sm_70} -mattr=+ptx70 ${GENGA_LLC_FLAGS--fp-contract=fast -nvptx-prec-divf32=1 -nvptx-prec-sqrtf32=0} "$tmp/$name.ll" -o "$tmp/$name.ptx"
  if grep -q '^\.target.*debug' "$tmp/$name.ptx"; then
    echo "$name would run without optimization: debug information is left in it" >&2
    return 1
  fi
}
jobs=()
for e in "${exports[@]}"; do
  # GENGA_ONLY=path: just this one, while tuning
  case ${e#__raygen__} in GENGA_*) ;; ${GENGA_ONLY:-*}) one "$e" & jobs+=($!) ;; esac
done
for j in "${jobs[@]}"; do wait "$j"; done
# all in one file; build-kernel.sh takes it apart
for f in "$tmp"/*.ptx; do
  name=$(basename "$f" .ptx)
  echo "// program ${name#__raygen__}"
  sed -E 's|[ \t]*//.*$||; /^[ \t]*$/d' "$f"
done > "$out"
