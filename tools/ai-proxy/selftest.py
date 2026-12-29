# Copyright (c) 2026 NET SERVICE OGX. Created by MIMMI MOHAMMED ELDJILALI.
# SPDX-License-Identifier: MPL-2.0

"""Self-test of ai_proxy.py with stand-ins for the model APIs (no key, no
network): HTTP handling, the request each provider sends, and the
translation of a plan into the line protocol. Run:
    python3 tools/ai-proxy/selftest.py"""
import io
import json
import os
import sys
import threading
import time
import types
import urllib.error
import urllib.request

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import ai_proxy  # noqa: E402

PLAN = {"steps": [
    {"tool": "say", "args": ["سأكتب الملاحظة.\nثم أعرضها."]},
    {"tool": "write_file", "args": ["/disk/ai/todo.txt", "buy milk\tand bread\nline 2"]},
    {"tool": "format_disk", "args": ["/disk"]},  # not a tool: dropped
    {"tool": "read_file", "args": ["/disk/ai/todo.txt"]},
]}
WANT = ["say\tسأكتب الملاحظة.\\nثم أعرضها.",
        "write_file\t/disk/ai/todo.txt\tbuy milk and bread\\nline 2",
        "read_file\t/disk/ai/todo.txt"]


def check(body: str) -> None:
    assert body.splitlines() == WANT, repr(body)


def post(port: int, text: str, token: str = "selftest-token") -> str:
    req = urllib.request.Request(f"http://127.0.0.1:{port}/v1/plan", data=text.encode(), method="POST",
                                 headers={"Authorization": f"Bearer {token}"})
    try:
        return urllib.request.urlopen(req).read().decode()
    except urllib.error.HTTPError as e:
        return f"HTTP {e.code}: " + e.read().decode()


# DeepSeek: replace urlopen for the API call only.
sent = {}
local = {}
LOCAL_PLAN = {"say": PLAN["steps"][0]["args"][0], "steps": PLAN["steps"][1:]}
real_urlopen = urllib.request.urlopen


class FakeResponse(io.BytesIO):
    def __enter__(self):
        return self

    def __exit__(self, *a):
        return False


def fake_urlopen(req, timeout=None):
    if getattr(req, "full_url", "").startswith(ai_proxy.DEEPSEEK_URL):
        sent.update(json.loads(req.data), auth=req.get_header("Authorization"))
        reply = {"choices": [{"finish_reason": "stop",
                              "message": {"content": json.dumps(PLAN)}}]}
        return FakeResponse(json.dumps(reply).encode())
    if getattr(req, "full_url", "") == ai_proxy.LOCAL_URL:
        local.update(json.loads(req.data), auth=req.get_header("Authorization"))
        return FakeResponse(json.dumps({"done_reason": "stop",
                                        "message": {"content": json.dumps(LOCAL_PLAN)}}).encode())
    return real_urlopen(req, timeout=timeout) if timeout else real_urlopen(req)


ai_proxy.urllib.request.urlopen = fake_urlopen
os.environ["DEEPSEEK_API_KEY"] = "test-key"
threading.Thread(target=ai_proxy.serve, args=("127.0.0.1", 18091, False, "deepseek", "selftest-token"), daemon=True).start()
time.sleep(0.5)
check(post(18091, "اكتب ملاحظة"))
assert sent["model"] == ai_proxy.DEEPSEEK_MODEL and sent["auth"] == "Bearer test-key"
assert sent["response_format"] == {"type": "json_object"}
assert "json" in sent["messages"][0]["content"] and sent["messages"][1]["content"] == "اكتب ملاحظة"
assert real_urlopen("http://127.0.0.1:18091/health").read() == b"ok\n"
del os.environ["DEEPSEEK_API_KEY"]
assert "no DeepSeek API key" in post(18091, "hi")
assert post(18091, "hi", token="wrong").startswith("HTTP 401"), "a wrong token is refused"
print("deepseek: ok")

# Local: Ollama on this machine, no key.
threading.Thread(target=ai_proxy.serve, args=("127.0.0.1", 18093, False, "local", "selftest-token", "small"), daemon=True).start()
time.sleep(0.5)
check(post(18093, "اكتب ملاحظة"))
assert ai_proxy.LOCAL_URL.startswith("http://127.0.0.1:"), "local means this machine"
assert local["model"] == "small" and local["auth"] is None and local["format"] == ai_proxy.LOCAL_SCHEMA
assert set(ai_proxy.ARITY) | {"say"} == set(ai_proxy.TOOLS), "every tool, and only tools"
print("local: ok")

# Claude: a stand-in SDK client, if the SDK is installed.
try:
    import anthropic
except ImportError:
    print("claude: skipped (no anthropic SDK)")
    sys.exit(0)
seen = {}


class FakeMessages:
    def create(self, **kw):
        seen.update(kw)
        return types.SimpleNamespace(stop_reason="end_turn",
                                     content=[types.SimpleNamespace(type="text", text=json.dumps(PLAN))])


anthropic.Anthropic = lambda: types.SimpleNamespace(beta=types.SimpleNamespace(messages=FakeMessages()))
threading.Thread(target=ai_proxy.serve, args=("127.0.0.1", 18092, False, "claude", "selftest-token"), daemon=True).start()
time.sleep(0.5)
check(post(18092, "اكتب ملاحظة"))
assert seen["model"] == ai_proxy.CLAUDE_MODEL and seen["fallbacks"] == "default"
print("claude: ok")
print("proxy self-test: ok")
