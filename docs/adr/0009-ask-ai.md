# 0009: Ask AI reads through the MCP server, inside the app

Status: accepted by the owner, 25 December 2026

## Context

WinMon has a panel that answers questions about the computer with a model of the user's choice. ResourceMon already has an
MCP server whose tools have limits, checks and privacy rules.

## Decision

- **One set of tools.** The app runs the MCP server inside itself while a question is answered, and speaks MCP with it over
  memory. The model gets the tools that only read, and one that records an incident, which first asks the user each time. What an agent may not see, Ask AI cannot see either.
- **Off by default.** The user chooses among Claude, OpenAI, and five local programs: Ollama, LM Studio, Jan, Unsloth
  Desktop and llama.cpp.
- **Readings are shown before they leave the computer.** With an online provider the user reviews each batch, unless they
  choose "Send readings" or "No readings". A chat goes to another online provider only after a question.
- **The model changes nothing by itself.** It can suggest one capture rule, and only the user's button turns it on. It can record
  an incident, and only after the user agrees to that recording. It gets the name of the file, not its readings.
- **Keys** are in the system's store for passwords (`keyring`), never in settings, logs or chats. The key of a local program
  belongs to its address. Local addresses must be `127.0.0.1` or `[::1]`, and redirections are not followed.
- **Plain requests, not an SDK.** All providers but Claude share the form of chat completions. One small reader with firm limits
  serves both forms with the HTTP client that the network test already uses. The `anthropic` crate would add a second one.
- **A conversation only grows.** Claude checks that nothing before its thinking changed. So instructions, tools and earlier messages
  stay as sent, and the local time is part of each question. When that is impossible, such as after a stopped answer or
  another provider, the chat goes on from its plain questions and answers.

## Consequences

- While a question is answered, a second collector runs in the app, and rests when nobody asks.
- Chats are kept in `chats.json` beside the settings, the newest 100. Until 27 December 2026 the readings were left out. The
  owner then decided to keep them as WinMon does, so that reopened chats have their charts and buttons. Each chat has a file in
  `chat-readings` with up to 2 MB of them, the newest first, which is deleted with the chat. If
  `chats.json` is damaged, both are kept for repair, as `chats.invalid.json` and `chat-readings.invalid`. They can hold names of programs and
  network addresses, and are never sent again with a later question to another provider.
- Claude Opus 5.6, the first choice, needs an organization that allows 30 days of retention. A declined question is not sent to
  another model automatically; the panel says so.
- On Linux, keys need a running Secret Service, such as GNOME Keyring or KWallet.
- Local models get 14 tools instead of all, because their context is short.
