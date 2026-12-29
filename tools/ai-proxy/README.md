# AI planner proxy

Connects the Sefar OS assistant (`/bin/ai`) to a language model. It runs on a machine you trust (your Mac, or a server on your network), keeps the provider's API key, and answers the assistant in the planner protocol of [`docs/ai.md`](../../docs/ai.md). Sefar OS never sees the key, and every step the model proposes still goes through the Permission Gateway, your approval and the kernel sandbox.

Three providers:

| Provider | Model | Needs | Key |
|---|---|---|---|
| `deepseek` (default) | `deepseek-flash`, JSON output | Python 3 only | `DEEPSEEK_API_KEY` (platform.deepseek.com) |
| `claude` | `claude-opus-5-5`, structured output | `pip install anthropic` | `ANTHROPIC_API_KEY` (console.anthropic.com) |
| `local` | the one named with `--model` | [Ollama](https://ollama.com) on this machine | none |

Requests go to the provider you choose (DeepSeek's servers, or Anthropic's; `local` sends nothing out), under that provider's terms.

## Run (DeepSeek)
Put the key in the proxy's environment only, never in Sefar OS or in the repository:
```
export DEEPSEEK_API_KEY=...
python3 tools/ai-proxy/ai_proxy.py --once "اعرض الملفات في /disk"
python3 tools/ai-proxy/ai_proxy.py
```
The first command prints the plan for one request; the second serves on port 8090, only to clients on local networks.

## Run (Claude)
```
python3.12 -m venv tools/ai-proxy/.venv
tools/ai-proxy/.venv/bin/pip install anthropic
export ANTHROPIC_API_KEY=...
tools/ai-proxy/.venv/bin/python tools/ai-proxy/ai_proxy.py --provider claude
```

## Run (a model on this machine)
```
python3 tools/ai-proxy/ai_proxy.py --provider local --model qwen3:4b
```
The request goes to Ollama on `127.0.0.1` and never leaves the machine.

## Point Sefar OS at it
When it starts, the proxy prints its token: a random password it made on the first run and keeps in `tools/ai-proxy/token` (or set your own with `SEFAR_AI_TOKEN` or `--token`). Requests without it are refused, so other machines on your network cannot use your API key. In `/disk/system.cfg` (on the save partition), put the proxy machine's address and the token:
```
ai.backend   192.168.1.20:8090
ai.token     the-token-the-proxy-printed
```
In QEMU the Mac is `10.0.2.2`. Then open the Assistant on the desktop, or run `ai -i`, and ask in English or Arabic.

## What it sends
The request text, with a system prompt that lists the tools and the system's rules. The model answers with a plan as JSON; the proxy turns it into protocol lines, starting with a `say` step (the model's message to you), and drops anything that is not a known tool. Errors (no key, no balance, rate limits) come back as a `say` step, so the assistant shows them.

To try a running proxy from inside Sefar OS, build the kernel tests with its address: `AI_LIVE_BACKEND=10.0.2.2:8090 KTEST_ONLY="ai: a live" make iso FEATURES=ktest BOOT_MENU_TIMEOUT=0`, then boot it with `NET=1` (`scripts/test-boot.sh`). Normal test runs never call the model.

`selftest.py` checks both providers with stand-ins for their APIs (no key, no network).
