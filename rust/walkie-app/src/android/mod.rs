// SPDX-License-Identifier: MIT
//! Android platform layer: NDK FFI, NativeActivity glue, AAudio and the Java
//! bridge.  Nothing outside this module knows that Android exists.

pub mod audio;
pub mod ffi;
pub mod glue;
pub mod jni;
