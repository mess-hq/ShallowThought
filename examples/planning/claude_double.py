"""Restricted Claude Code fixture. Check auth and print as separate processes."""


def claude_main():
    home = Path(os.environ["CLAUDE_CONFIG_DIR"])
    args = sys.argv[1:]
    checking = args[-3:] == ["auth", "status", "--json"]
    model = "claude" if checking else args[args.index("--model") + 1]
    mode = behavior(home, model)
    assert "CODEX_HOME" not in os.environ
    assert "ANTHROPIC_API_KEY" not in os.environ
    assert "ANTHROPIC_BASE_URL" not in os.environ
    assert Path.cwd().samefile(os.environ["TMPDIR"])
    assert not list(Path.cwd().iterdir())
    assert {"--restricted", "--safe-mode", "--strict-mcp-config"} <= set(args)
    settings = json.loads(args[args.index("--settings") + 1])
    assert settings == {"disableAllHooks": True, "forceLoginMethod": "claudeai", "fallbackModel": []}
    assert os.environ["CLAUDE_AGENT_SDK_DISABLE_BUILTIN_AGENTS"] == "1"
    for key in ("CLAUDE_MDS", "FILE_MENTIONS", "GIT_INSTRUCTIONS", "MODEL_ACCESS_FALLBACK"):
        assert os.environ["CLAUDE_CODE_DISABLE_" + key] == "1"
    assert os.environ["CLAUDE_CODE_MAX_RETRIES"] == "0"
    assert os.environ["MAX_STRUCTURED_OUTPUT_RETRIES"] == "1"
    raw = sys.stdin.buffer.read()
    if checking:
        assert raw == b"" and "--json-schema" not in args
        n = claim(home, "check")
        publish(home / f"{n}.login", json.dumps({"arguments": args, "stdin": len(raw)}).encode())
        next_call = len(list(home.glob("*.stdin"))) + 1
        publish(home / f"{n}.auth", json.dumps([os.getpid(), str(Path.cwd()), next_call]).encode())
        if mode == f"block-check-{n}":
            wait(home, model)
        if mode == f"dirty-check-{n}":
            Path("context.md").write_text("PRIVATE_CONTEXT")
        print(json.dumps({
            "loggedIn": True, "authMethod": "claude.ai", "apiProvider": "firstParty",
            "subscriptionType": "unknown" if mode == f"deny-check-{n}" else "pro",
            "account": "PRIVATE_ACCOUNT",
        }), flush=True)
        return

    assert args[0] == "-p"
    assert model in ("claude-sonnet-4-6", "claude-fable-5", "claude-opus-4-6")
    for name, value in (
        ("--tools", ""), ("--disallowedTools", "mcp__*"),
        ("--output-format", "json"), ("--max-turns", "1"), ("--permission-mode", "dontAsk"),
        ("--permission-prompts", "none"), ("--system-prompt-snapshot", "off"),
    ):
        assert args[args.index(name) + 1] == value
    assert {"--no-session-persistence", "--no-chrome", "--disable-slash-commands"} <= set(args)
    assert "Never use tools" in args[args.index("--system-prompt") + 1]
    assert args[-2] == "--json-schema"
    assert not any("Sweep" in s for s in args)
    request = json.loads(raw)
    check_version(request)
    n = claim(home, "call")
    (home / f"{n}.recipient").write_text(json.dumps(["claude", model]))
    # Every value the CLI received, so a repeated or stray option shows.
    publish(home / f"{n}.effort", json.dumps([
        args[i + 1] for i, arg in enumerate(args) if arg.startswith("--effort")
    ]).encode())
    publish(home / f"{n}.stdin", raw)
    (home / f"{n}.schema").write_text(hashlib.sha256(args[-1].encode()).hexdigest())
    if request["role"] == "evaluator" or request["version"] == 3:
        publish(home / f"{n}.schema-bytes", args[-1].encode())
        assert all("private_ids_marker" not in arg for arg in args)
    publish(home / f"{n}.process", json.dumps([os.getpid(), str(Path.cwd())]).encode())
    if mode == f"block-{request['role']}":
        wait(home, model)
    if mode == f"fail-{request['role']}":
        print("PRIVATE_DIAGNOSTIC", file=sys.stderr)
        sys.exit(3)
    payload = {
        "type": "result", "subtype": "success", "is_error": False, "num_turns": 1,
        "model": model, "total_cost_usd": 0.017,
        "usage": {"input_tokens": 19, "cache_read_input_tokens": 3,
                  "cache_creation_input_tokens": 1, "output_tokens": 11},
        "structured_output": response(request, mode, model),
    }
    if request["role"] == "methodology":
        if mode == "wrong-model":
            payload["model"] = "claude-haiku-4-5"
        if mode == "two-results":
            payload["earlier_results"] = [{"result": "PRIVATE_RESULT"}]
        if mode == "conflicting":
            payload["result"] = "{}"
        if mode == "web-tool":
            payload["usage"]["server_tool_use"] = {"web_search_requests": 1}
    encoded = json.dumps(payload, ensure_ascii=False)
    if mode == "duplicate-answer-key" and request["role"] == "methodology":
        # Preserve both copies through the native decoder to the role validator.
        encoded = encoded.replace('"version": 1', '"version": 1, "version": 1', 1)
    print(encoded, flush=True)
    print("PRIVATE_DIAGNOSTIC", file=sys.stderr)
