// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: MIT

//! Where the stack is, so that the pattern parser and the matcher can stop before they overflow it.

/// An address on the stack of the caller of this function: where the stack is now, to compare with where it began.
#[inline(never)]
pub(crate) fn stack_mark() -> usize {
    let here = 0u8;
    &here as *const u8 as usize
}
