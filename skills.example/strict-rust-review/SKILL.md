---
name: strict-rust-review
description: Audit Rust code for unwrap panics, async blocking, error handling, and Windows path safety.
license: MIT
---

# Strict Rust Review

When writing or reviewing Rust code:
1. Flag any `.unwrap()` or `.expect()` on fallible runtime I/O, JSON parsing, or user input.
2. Check async tasks for blocking std::fs or long-held `std::sync::Mutex` locks across `.await` points.
3. Ensure child processes clean up properly on cancellation and use `PathBuf` joins rather than hardcoded `/` separators.
4. Keep fixes concise and list any remaining edge cases clearly.
