# Sweep #92 · Linux summary CPU

From [ziflex/sweep #92](https://github.com/ziflex/sweep/issues/92), 22 December 2026

> The coordinator now polls briefly for listings (#75), which uses some CPU. How much has not been measured.

The issue estimates that three additional system calls per directory for identity and automount checks account for about 23 ms on tree. Preserve those checks. It also notes that Sweep builds a browsable tree for a summary while gdu keeps totals. Attribute CPU to polling, tree construction and system calls, and leave any residual unexplained. Check whether Linux profiling is permitted.
