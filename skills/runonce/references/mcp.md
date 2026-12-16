# Optional RunOnce MCP transport

When required by the host or user, use only exposed tools. Use `search`, `describe`, `check`, then `start` with the identical pinned target, input and repeat plus a unique key. For one round specify `{"mode":"count","count":1,"delayMs":0}` even for a preset. For explicit continuous execution specify `{"mode":"until_stopped","delayMs":10000}` with the requested interval. Query `status` by runId. `stop` defaults to after_round. Verify terminal state. Use `history` to find a missing runId among recent runs, then `diagnose` for failure evidence. Keep the same write precautions as CLI.

If `register` is enabled and authorized, supply absolute cwd, separate argv entries, expected 0 and a fresh key. Otherwise report missing capability. Never switch transports to bypass a restriction.
