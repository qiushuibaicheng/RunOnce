# Contributing

Use a Rust 2024 toolchain with Cargo, rustfmt and Clippy. Use a private temporary `SMP_HOME` when testing manually. The service, CLI and MCP share the root workspace. The GPUI Kit desktop is a separate build. Native dependencies are listed in [CI](.github/workflows/native.yml).

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo fmt --manifest-path desktop/Cargo.toml --all -- --check
cargo clippy --manifest-path desktop/Cargo.toml --all-targets --locked -- -D warnings
cargo test --manifest-path desktop/Cargo.toml --locked
```

The CLI starts its sibling service on demand. Run `python tools/test_cli.py target/debug` to exercise cold starts without MCP. Use `target/debug/smp`, `target/debug/runonce-mcp` or `desktop/target/debug/smp-desktop` with the same data directory. The precompiled example is added only at packaging time.

## Windows release checks

From the repository root with Python 3.10+ and the .NET 8 runtime, install the test dependency in a virtual environment and run these commands.

```powershell
python -m pip install mcp==1.30.0
cargo build --locked --bins -p smp
python tools/test_commands.py target/debug
python tools/package.py
python tools/windows.py
```

The first script builds a portable staging archive, checks local paths including the embedded binary, collects crate notices and runs a no-Cargo smoke test. The second downloads checksum-pinned WiX, builds and extracts the per-user MSI, checks hashes, runs the smoke test again and drives all MCP tools with the official Python client. To repeat the SDK test alone, use `python tools/test_mcp.py <extracted-bin-directory>`. Review third-party notices and any missing upstream licenses when updating lockfiles. Supplemental notices in `tools/licenses` cover workspace packages whose crates omit license files. Use only the Windows x64 MSI and its checksum as release assets.

For changes affecting execution, add a public-interface test, including any error or recovery path. Describe the observed result and OS in your pull request. Exclude run data and local logs. Contributions are under the MIT license.

The native command test uses throwaway data directories. It covers registration, digest drift, parameters, cancellation, command recipes, scheduling across service restarts and a two-way parallel barrier. On a clean test account, run `python tools/test_install.py <path-to-msi>` to verify the installed files and cleanup. The test refuses to overwrite an existing installation.
