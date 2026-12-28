---
name: minimal-diff
description: Enforce small, surgical, YAGNI-first code edits without unnecessary refactors.
license: MIT
---

# Minimal Diff Discipline

- Reuse existing helpers, types, and abstractions before introducing new ones.
- Modify only the files strictly necessary to satisfy the request.
- Do not reformat unrelated code or rename existing symbols unless explicitly asked.
- Verify the final diff compiles or passes targeted tests before reporting completion.
