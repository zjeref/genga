; Linked into the GPU code by ptx-link.sh: what Rust cannot say about kinds of memory.
target datalayout = "e-p6:32:32-i64:64-i128:128-i256:256-v16:16-v32:32-n16:32:64"
target triple = "nvptx64-nvidia-cuda"

; The launch parameters of OptiX are constants: reading them costs next to nothing, if the compiler knows.
; The size is generous, genga-kernel-gpu checks it.
@genga_launch = addrspace(4) externally_initialized global [2048 x i8] undef, align 16

define ptr @genga_launch_address() alwaysinline nounwind memory(none) {
  ret ptr addrspacecast (ptr addrspace(4) @genga_launch to ptr)
}
; Reading them through an address that is worked out at run time was no faster (measured 26 Dec 2026), and in the
; biggest kernel the driver then read from wrong places: error 700 with occlusion, toon materials and shadow catchers.
