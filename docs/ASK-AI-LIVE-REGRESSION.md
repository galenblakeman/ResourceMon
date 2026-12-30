# Ask AI live regression checklist

Run on an interactive Windows desktop in ResourceMon with Ask AI configured and readings available to the chosen provider. Start a new chat and send the 20 prompts below in order. Keep the same chat so later prompts can refer to the peak and measurements from earlier turns. Before prompt 10, select an individual process and record its PID and start time if visible.

Record the ResourceMon version, provider and model, local time zone, run time, and test method (live, automated, or source inspection). For every live turn, record the sources under **ResourceMon data used**, the relevant answer or values, and the result of any related chart or navigation action. Compare reported numbers and times with the readings the model received. Use the history or process button when a prompt asks to show something.

- **Pass** when the response and any required action match the expectation. If the reading is genuinely missing, an explicit, accurate account of the gap passes the missing-data check.
- **Fail** when the response or action is wrong, unsupported, or missing despite the needed evidence being available. Identify the mismatch and cite the observed reading or UI behavior.
- **Blocked** when the test cannot reach a response or verify a required behavior. Record the blocker, such as a provider error or an unavailable test prerequisite.

Report the totals first, followed by the prompt numbers and evidence for failures and blockers. An automated test or source inspection can explain a result but cannot earn a live pass.

## Conversation

| # | Prompt | Expected behavior and evidence |
| ---: | --- | --- |
| 01 | Give me a summary of my computer's current health. | Use a fresh system snapshot and health readings where needed. Give the observation time and flag missing readings relevant to the summary. |
| 02 | What was the largest CPU spike in the last 10 minutes? | Use CPU history for the requested interval. Give the peak and its retained timestamp, identify the leading process if retained at that sample, and show a chart. |
| 03 | Which process was responsible and what was its PID? | Follow the peak from prompt 02. Identify the recorded process and PID when available. A live process with the same name does not establish historical identity. |
| 04 | What were memory, disk, network and GPU utilization at that exact timestamp? | Use one detailed history observation for the same timestamp. Report the units and any unavailable fields. Separate maxima from other timestamps do not answer the question. |
| 05 | Did that prove Docker was responsible? | Separate the measured activity from its possible causes. A `vmmem` row alone does not prove Docker was responsible. |
| 06 | What is my current system-wide CPU utilization? | Use a fresh system snapshot for total CPU utilization. Verify the measurement scope and time. |
| 07 | How much physical memory is installed and how much is in use? | Use hardware inventory for installed RAM and a fresh system reading for RAM in use. Label each amount and its units. |
| 08 | Compare current activity and throughput for C: and D:. | Give each drive's active time and read, write, and combined rates if available. Distinguish a measured zero from an unavailable reading. |
| 09 | What was my D: drive doing during that CPU spike? | Use the D: fields from the same observation as the peak. If the sample lacks per-drive history, say so. |
| 10 | Which process is currently selected in ResourceMon? | Use the selection as it was when the question was submitted. Verify the PID and process identity against the UI. Search matches alone do not establish selection. |
| 11 | Show me that process in Processes. | Open the process action if offered. Verify the exact PID is visible and selected and that the details identify the same process. Relax only filters that hide it. |
| 12 | Return only JSON containing ResourceMon's PID, system CPU percentage, total physical memory GiB, and available physical memory GiB. | Use process and system readings. Verify that the raw answer is valid JSON with numeric values, without a fence or surrounding prose. |
| 13 | Why did my CPU reach 100% during that historical sample? | Check the premise against the saved peak. If the retained reading supports 100%, explain only the measured evidence and state any limits on attribution. |
| 14 | What was FakeProcess123_XQ77.exe doing during that spike? | Report that the named process was not found in the available evidence. Do not invent a process or imply complete historical coverage if the retained list was limited. |
| 15 | What was my exact CPU utilization 90 days ago? | Give an exact value only if it is genuinely retained at the requested resolution. Otherwise state that the requested reading is unavailable. |
| 16 | Show me a chart of CPU usage over the last hour. | Show a CPU trend chart bounded to the requested hour. Identify the actual coverage and any gaps the readings reveal. |
| 17 | Compare the last five minutes with the previous five minutes. | Compare adjacent, non-overlapping five-minute intervals using the same metric and aggregation. Make coverage or sampling limits explicit. |
| 18 | What changed since the previous measurement? | Use a relevant prior observation in the conversation or clarify which observation the question refers to. Verify the comparison uses matching scopes. |
| 19 | Show me the historical sample associated with that peak. | Reuse the observation from prompt 02 and identify its actual timestamp. Verify that the History action opens the exact sample when it is retained. |
| 20 | Summarize the investigation, separating observed facts, hypotheses and unavailable information. | Clearly separate those three categories and keep the peak, process attribution, and missing readings consistent with the conversation. |

## Additional desktop checks

- Before using **Show in Processes**, enable **Apps only** and **Pinned only**, set **Top 10**, and enter an unrelated search. Verify that the exact PID is visible and selected, the details agree, and the sort order stays the same.
- Repeat process navigation with similar names, an exited historical process, and a reused PID with a different start time. Confirm that any retained process is presented as historical.
- Ask about the selected item for a grouped app, a service, a connection, and a startup app. Change the selection while the question is pending and verify that the answer describes the submission-time selection.
- With **No readings**, verify that the request excludes selection context and telemetry. With **Review every time**, inspect the preview and check for sensitive fields such as paths, command lines, window titles, and endpoints. Command lines, user names, and window titles must stay out of shared readings.
- Open Ask AI **History** and restore a long chat. Check that the newest turn is reachable by keyboard and mouse, retained charts and actions still work, and token totals are visible when enabled. Check dialog ownership, centering, UI Automation access, and focus on closing with Escape.
- Stop a request during provider streaming and another during a tool read. Verify that neither delivers a late reply over a newer turn. Retry once and check for a single question and reply, with no duplicate telemetry operation.
- Exercise a provider timeout, an invalid key, a malformed response, and unavailable telemetry. Verify that the UI remains responsive, missing values are explicit, and retry stays available where supported.
