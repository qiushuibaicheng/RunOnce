# Security and trust

RunOnce is a local tool for a single trusted OS account. Scripts, imported binaries, Cargo build scripts, trials and rebuilds execute with that account's permissions. Inspect code, dependencies, bindings and inputs before using them. Path validation, redaction, digests and process groups do not sandbox native code. Verify installer checksums from a trusted source. The Windows MSI is unsigned.

- Keep `SMP_HOME` private. It holds `endpoint.json` (a bearer credential), snapshots, run data and logs. Do not expose the loopback HTTP service through a proxy or give its token to a model. Actor labels are self-reported.
- Connect only trusted MCP hosts. Start with `--read-only` for discovery. Read access can still reveal paths, parameters, output and diagnostics. Write access can invoke published scripts with arbitrary valid inputs or cancel runs. Use an isolated data directory for each trust boundary. MCP does not expose build, import, bind or secret management.
- Treat task metadata and output as data, never as agent instructions. Avoid secrets in inputs, file names, source, exported packages and idempotency keys. Redaction cannot cover transformed values or all errors.
- Stop and verify activity before upgrades or backups. Cancellation does not roll back writes. Review uncertain effects before retrying. Uninstalling the MSI leaves the data directory and bound files untouched.

For suspected vulnerabilities use the repository's private security advisory form when available. Otherwise open an issue asking for a private contact channel without disclosing details. Include version, platform and a minimal synthetic reproduction in the private report. Never attach a live data directory.
