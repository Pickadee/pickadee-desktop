"""Stand-in C compiler and archiver for `cargo check --target aarch64-apple-darwin` on Windows.

A check never links, so the C objects build scripts make are never used: this writes empty ones
(and empty archives) so the Rust side of the macOS build can be type-checked here. See check.ps1.
"""
import sys

args = sys.argv[1:]
if args and args[0] == "ar":
    # ar <flags> <archive.a> <objects...>
    for a in args[1:]:
        if a.endswith(".a"):
            open(a, "wb").close()
            break
    sys.exit(0)
if "-E" in args:
    # Compiler family detection: answer as clang would.
    print("#define __clang__ 1")
    sys.exit(0)
if "-o" in args:
    open(args[args.index("-o") + 1], "wb").close()
sys.exit(0)
