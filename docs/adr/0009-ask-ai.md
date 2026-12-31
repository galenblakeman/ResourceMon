# 0009: Ask AI reads through the MCP server, inside the app

Status: accepted by the owner, 25 December 2026

## Context

WinMon has a panel that answers questions about the computer with a model of the user's choice. ResourceMon already has an
MCP server whose tools have limits, checks and privacy rules.

## Decision

- **One set of readings.** The app runs the MCP server inside itself while a question is answered, and speaks MCP with it over
  memory. The model gets read-only tools and one that records an incident, which first asks the user each time. A desktop-only
  read can include the monitor's PID and the process selection captured at submission. Its Processes button checks both the PID
  and the start token against the live list before selecting a row. This read follows the same sharing choices as telemetry.
- **Off by default.** The user chooses among Claude, OpenAI, and five local programs: Ollama, LM Studio, Jan, Unsloth
  Desktop and llama.cpp.
- **Readings are shown before they leave the computer.** With an online provider the user reviews each batch, unless they
  choose "Send readings" or "No readings". A chat goes to another online provider only after a question.
- **The model changes nothing by itself.** It can suggest one capture rule, and only the user's button turns it on. It can record
  an incident, and only after the user agrees to that recording. It gets the name of the file, not its readings.
- **Keys** are in the system's store for passwords (`keyring`), never in settings, logs or chats. The key of a local program
  belongs to its address. Local addresses must be `127.0.0.1` or `[::1]`, and redirections are not followed.
- **Plain requests, not an SDK.** All providers but Claude share the form of chat completions, into which Ollama's own is
  turned. One small reader with firm limits serves both forms with the HTTP client that the network test already uses. The `anthropic` crate would add a second one.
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
- Local models get a bounded set of read-only tools, including recent history, exact observations, trend charts and
  adjacent-interval comparisons. The app keeps full chart readings and sends the summary to models when it can draw
  a chart without sending every point.
- Since 30 December 2026 a local model gets the same tools for every question, in fewer words than an online one. Before, words of
  the question chose them, and that hid every fitting tool from 29 of the 113 questions of the
  [evaluation](../ask-ai-evaluation.md). A fixed list is longer on average but shorter than the longest one was, and
  the model program can keep it from question to question. Arguments are checked before a read. A summary of the last 15
  minutes or less is sent to the readings of every second instead.
- Texts that help a model to choose or to read belong in the MCP server, so that other clients get them too: what each tool is
  for, which one comes next, amounts in GiB, and what a reading lacks.
- Since 29 December 2026 Ollama is asked through its own chat API, for a context of 16,384 tokens. By itself it takes 4,096 on
  a graphics card with less than about 24 GB, and through chat completions a program cannot change that. The instructions
  and tools need 3,300 tokens, and one list of processes 3,600. So Ollama dropped the question without an error, and none
  of four questions was answered. Its messages are turned into the form of chat completions and back, so the rest of the
  app knows one form. Ollama loads a model again when another program uses it with another context.
- Since 31 December 2026 the cloud models of Ollama are refused. Its local API passes their chats on to a server, though the
  app says that nothing leaves the computer for a local program, and so shows no readings before they are sent.
- Since 30 December 2026 a model that LM Studio has not loaded yet is loaded with that context too, through its own API. By
  itself it also takes 4,096, and chat completions cannot change that. One that the user loaded with less than 8,192 is not
  touched: the panel says what to do. With a loaded model, its existing context controls how much old text can be sent
  and how much room is left for generation. Local requests use recent plain turns and a compact reminder of the
  investigation peak and previous observation.
- Since 30 December 2026 the numbers of a finished answer of a local model are compared with its readings, because small models
  add and divide wrongly. A number counts if it is in a reading or in the chat, also rounded or in another unit, or if it is a sum,
  difference or share of amounts that stand beside it or in the last three answers. Amounts per second also count over a minute, an hour or a
  day. If one has no source, the model gets one chance to
  correct its answer. The correction replaces the answer only if fewer such numbers are left, and a note says which were
  corrected. Those that stay are named in a note. No answer is held back, and none is changed without a note.
- A local model that gives such numbers without having read anything is asked once to read, or to say that the question is a
  general one. Then its answer stays without a note.
- The check also reads what the sentence says about a number (`claims.rs`): the program or device, the resource, whether it is a peak, an
  average or a present value, and the last so many hours. A number that the readings have only for something else counts as wrong, such as
  the total of all programs for two of them. Where the sentence says nothing plain, or two things at once, the number stays. So a number
  without a note can still answer another question. Whole numbers up to 12 are never questioned.
- For such a number the app adds up, subtracts and divides what the readings have of the programs that the sentence names. The model gets these
  results with the request to correct itself, and they stand below the answer if it does not.
- Answers of online models are checked too, but the model is not asked again, because that would send and cost more. A note names what
  could not be checked. How often such a note is a false alarm was not measured with these models.
- Since 29 December 2026 the model gets and gives times as local ones with their offset, such as `2026-01-31T08:30:00-06:00`. A
  local model that had to convert them was often wrong by hours. The MCP server itself still returns universal time.
- Exact history reads retain millisecond precision. Each new sample can keep up to eight individual CPU leaders by executable
  name, PID, start token and CPU percentage, alongside the existing executable totals. Earlier recordings report individual
  measurements as unavailable. The recent-history tools can cover up to fifteen minutes of samples.
- In an active chat, a recent peak lookup retains its exact observation for follow-ups. Trend charts and interval comparisons
  can show other peaks while keeping the investigation's target. Ask AI can also retrieve the latest structured measurement
  to compare matching scopes. These reads use the same sharing choices as fresh readings and reset when the chat or provider
  connection changes.
