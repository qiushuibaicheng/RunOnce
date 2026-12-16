"""Run against an extracted distribution using the official MCP Python SDK."""
import asyncio
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from mcp import ClientSession, StdioServerParameters
from mcp.client.stdio import stdio_client
from mcp.shared.exceptions import McpError

from package import SUFFIX


async def session(bins, data, readonly=False):
    config = StdioServerParameters(
        command=str(bins / ("runonce-mcp" + SUFFIX)),
        args=["--home", str(data), "--start-service"] + (["--read-only"] if readonly else []),
        env={"PATH": str(bins), **{k: os.environ[k] for k in ("SYSTEMROOT", "TEMP", "TMP") if k in os.environ}},
    )
    async with stdio_client(config) as pipes, ClientSession(*pipes) as client:
        hello = await client.initialize()
        assert hello.serverInfo.name == "runonce"
        names = {tool.name for tool in (await client.list_tools()).tools}
        assert len(names) == (8 if readonly else 10)

        async def call(name, **args):
            result = await client.call_tool(name, args)
            assert not result.isError, result
            return json.loads(result.content[0].text)

        assert await call("active") == []
        if readonly:
            assert names.isdisjoint({"start", "stop"})
            for tool in ("start", "stop"):
                try:
                    await client.call_tool(tool, {})
                except McpError as e:
                    assert e.error.code == -32602
                else:
                    raise AssertionError(tool)
            return

        subprocess.run([bins / ("smp" + SUFFIX), "--home", data, "example"],
                       check=True, stdout=subprocess.PIPE, timeout=30)
        target = (await call("search", query="帮我归档今天的日报", limit=1))[0]["target"]
        assert target == "preset:daily-report@1"
        assert "source" in (await call("describe", target=target))["inputSchema"]["required"]
        assert (await client.call_tool("status", {"runId": "../storage"})).isError
        assert (await client.call_tool("start", {"target": target})).isError
        args = dict(target=target, repeat=dict(mode="until_stopped", delayMs=30000))
        check = await call("check", **args)
        assert check["ready"] and check["repeat"] == args["repeat"]
        run = await call("start", key="sdk-1", **args)
        assert run == await call("start", key="sdk-1", **args)
        assert (await client.call_tool("start", {"target": target, "key": "sdk-1"})).isError
        rid = dict(runId=run["runId"])
        assert len(await call("active")) == 1
        for _ in range(100):
            state = await call("status", **rid)
            if state["phase"] == "waiting":
                break
            await asyncio.sleep(.1)
        assert state["phase"] == "waiting" and "input" not in state
        assert (await call("stop", **rid))["outcome"] == "stopped"
        assert (await call("status", full=True, **rid))["round"] == 1
        assert not (await call("diagnose", **rid))["needsReview"]
        artifacts = await call("artifacts", **rid)
        assert len(artifacts) == 2
        for item in artifacts:
            assert (await call("artifact", artifactId=item["artifactId"]))["status"] == "verified"
        assert await call("active") == []


def test(bins):
    with tempfile.TemporaryDirectory(prefix="runonce-mcp-") as folder:
        data = Path(folder) / "测试 data"
        try:
            asyncio.run(session(bins, data))
            asyncio.run(session(bins, data, readonly=True))
        finally:
            if (data / "endpoint.json").exists():
                cli = [bins / ("smp" + SUFFIX), "--home", data, "--json"]
                for item in json.loads(subprocess.check_output([*cli, "active"])):
                    subprocess.run([*cli, "stop", item["runId"], "--now"], check=True)
                subprocess.run([*cli, "shutdown"], check=True)
                for _ in range(100):
                    if not (data / "endpoint.json").exists():
                        break
                    time.sleep(.05)
                time.sleep(.2)
    print("MCP SDK checks passed")


if __name__ == "__main__":
    test(Path(sys.argv[1]).resolve())
