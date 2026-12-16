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


async def session(bins, data, readonly=False, manage=False, restricted=False):
    config = StdioServerParameters(
        command=str(bins / ("runonce-mcp" + SUFFIX)),
        args=["--home", str(data), "--start-service"] + (["--read-only"] if readonly else []) +
             (["--manage"] if manage else []) + (["--allow-target", "agent.script@1"] if restricted else []),
        env={"PATH": str(bins), **{k: os.environ[k] for k in ("SYSTEMROOT", "TEMP", "TMP") if k in os.environ}},
    )
    async with stdio_client(config) as pipes, ClientSession(*pipes) as client:
        hello = await client.initialize()
        assert hello.serverInfo.name == "runonce"
        names = {tool.name for tool in (await client.list_tools()).tools}
        assert len(names) == (9 if readonly else 19 if manage else 11)

        async def call(tool_name, **args):
            result = await client.call_tool(tool_name, args)
            assert not result.isError, result
            return json.loads(result.content[0].text)

        assert await call("active") == []
        assert "history" in names
        assert (await client.call_tool("history", {"limit": 0})).isError
        if restricted:
            assert "register" not in names
            blocked = await client.call_tool("start", {"target":"preset:daily-report@1", "key":"blocked-1"})
            assert blocked.isError and "TARGET_NOT_ALLOWED" in blocked.content[0].text
            receipt = await call("start", target="agent.script@1", key="allowed-1")
            for _ in range(100):
                result = await call("status", runId=receipt["runId"], full=True)
                if result["phase"] == "ended":
                    break
                await asyncio.sleep(.1)
            assert result["detail"]["output"]["stdout"].strip() == "agent"
            history = await call("history", target="agent.script@1", limit=1)
            assert history[0]["runId"] == receipt["runId"]
            assert "input" not in history[0] and "detail" not in history[0]
            return
        if manage:
            script = data.parent / "任务.py"
            script.write_text("print('agent')", encoding="utf8")
            args = {"name":"agent.script", "cwd":str(data.parent), "argv":[sys.executable, script.name],
                    "aliases":["示范程序"],"key":"new-1"}
            receipt = await call("register", **args)
            assert receipt["revision"] == "agent.script@1" and await call("register", **args) == receipt
            assert (await call("search", query="示范程序"))[0]["target"] == "agent.script@1"
            task = {"target":"agent.script@1"}
            assert (await call("save", name="demo", task=task, key="save-1"))["ref"] == "preset:demo@1"
            await call("remove", name="agent.script", key="remove-1")
            assert not (await call("check", target="preset:demo@1"))["ready"]
            await call("restore", name="agent.script", key="restore-1")
            assert (await call("rollback", revision="agent.script@1", key="rollback-1"))["revision"] == "agent.script@2"
            await call("schedule", name="once", task=task, everyMs=60000, key="auto-1")
            assert len(await call("schedules")) == 1
            assert (await call("unschedule", name="once", key="auto-2"))["removed"]
            return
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
            asyncio.run(session(bins, data, manage=True))
            asyncio.run(session(bins, data, restricted=True))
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
