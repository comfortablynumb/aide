"""A scripted Agent Client Protocol agent for trying AIDE's Agent tool window
without a real agent. It needs no network and no model.

Configure it in `.aide/settings.toml`:

    [agent]
    command = ["python", "mock-agent/agent.py"]

What it does with a prompt:
  * "read <path>"            reads the file through the IDE and reports its size
  * "write <path> <text>"    asks for permission, then writes the file
  * anything else            echoes the prompt back in two chunks
"""
import json
import sys

next_id = 100
session = "mock-session"


def send(message):
    sys.stdout.write(json.dumps(message) + "\n")
    sys.stdout.flush()


def receive():
    line = sys.stdin.readline()
    return json.loads(line) if line else None


def call(method, params):
    """Sends a request to the IDE and waits for its response."""
    global next_id
    next_id += 1
    send({"jsonrpc": "2.0", "id": next_id, "method": method, "params": params})
    while True:
        message = receive()
        if message is None:
            sys.exit(0)
        if message.get("id") == next_id and "method" not in message:
            return message


def update(update_kind, **fields):
    send({"jsonrpc": "2.0", "method": "session/update", "params": {"sessionId": session, "update": {"sessionUpdate": update_kind, **fields}}})


def say(text):
    update("agent_message_chunk", content={"type": "text", "text": text})


def read_file(path):
    update("tool_call", toolCallId="read-1", title=f"Read {path}", kind="read", status="in_progress")
    answer = call("fs/read_text_file", {"sessionId": session, "path": path})
    failed = "error" in answer
    update("tool_call_update", toolCallId="read-1", status="failed" if failed else "completed")
    if failed:
        say(f"I could not read it: {answer['error']['message']}")
    else:
        content = answer["result"]["content"]
        say(f"{path} has {len(content.splitlines())} lines and {len(content)} characters.")


def write_file(path, text):
    update("tool_call", toolCallId="write-1", title=f"Write {path}", kind="edit", status="pending")
    options = [{"optionId": "allow", "name": "Allow", "kind": "allow_once"}, {"optionId": "reject", "name": "Reject", "kind": "reject_once"}]
    answer = call("session/request_permission", {"sessionId": session, "toolCall": {"toolCallId": "write-1", "title": f"Write {path}"}, "options": options})
    outcome = answer.get("result", {}).get("outcome", {})
    if outcome.get("optionId") != "allow":
        update("tool_call_update", toolCallId="write-1", status="failed")
        say("Okay, I left the file alone.")
        return
    answer = call("fs/write_text_file", {"sessionId": session, "path": path, "content": text + "\n"})
    failed = "error" in answer
    update("tool_call_update", toolCallId="write-1", status="failed" if failed else "completed")
    say(f"I could not write it: {answer['error']['message']}" if failed else f"Wrote {path}.")


def prompt(text, cwd):
    words = text.split()
    update("agent_thought_chunk", content={"type": "text", "text": "Deciding what to do"})
    if len(words) >= 2 and words[0] == "read":
        read_file(f"{cwd}/{words[1]}")
    elif len(words) >= 3 and words[0] == "write":
        write_file(f"{cwd}/{words[1]}", " ".join(words[2:]))
    else:
        say("You said: ")
        say(text)


def main():
    cwd = "."
    while True:
        message = receive()
        if message is None:
            return
        method, params = message.get("method"), message.get("params", {})
        if method == "initialize":
            send({"jsonrpc": "2.0", "id": message["id"], "result": {"protocolVersion": 1, "agentCapabilities": {}, "authMethods": []}})
        elif method == "session/new":
            cwd = params.get("cwd", ".")
            send({"jsonrpc": "2.0", "id": message["id"], "result": {"sessionId": session}})
        elif method == "session/prompt":
            prompt("".join(block.get("text", "") for block in params.get("prompt", [])), cwd)
            send({"jsonrpc": "2.0", "id": message["id"], "result": {"stopReason": "end_turn"}})
        elif "id" in message and method:
            send({"jsonrpc": "2.0", "id": message["id"], "error": {"code": -32601, "message": "not supported"}})


main()
