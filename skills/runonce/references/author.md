# Register existing work

Use the user's runtime and working directory. Inspect trusted scripts before running. Preserve files. Example in PowerShell, with month as a single variable argument

```powershell
smp add sales --cwd . --description "Paid sales by month" --alias 月报 --expected 0 --pin -- python report.py --month '{{month}}'
'{"month":"2026-10"}' | Set-Content -Encoding utf8 input.json
smp check sales@1 --input input.json --count 1 --json
smp save monthly sales@1 --input input.json --count 1 --expected 0 --description "Paid monthly report"
```

Use the actual revision returned. No execution yet. Supply complete input on a later override. Never interpolate values into shell code. Use `--entry` if interpreter switches hide the script. On Windows a Python app alias may fail `--pin` with PROGRAM_UNREADABLE. Ask the trusted interpreter for `sys.executable` and register that exact path, keeping the pin. A changed file may affect prior revisions. `--pin` blocks detected drift. Only use `--json-output` if stdout is exclusively JSON. `smp scan DIR` previews, `--apply` registers.

For new tasks keep the existing language. Use `smp init` only for the optional Rust SDK. `smp try DIR --input FILE --wait` has real effects. Publish via `smp publish --from-run ID` without rerunning. Use `smp artifacts ID` and `smp artifact ARTIFACT_ID` for tracked files.

For authorized scheduling use `smp schedule NAME TARGET --every-ms MS`, inspect `smp schedules`. Report `smp unschedule NAME` plus `smp stop ID` for any active run. Removing a schedule leaves started work active.
