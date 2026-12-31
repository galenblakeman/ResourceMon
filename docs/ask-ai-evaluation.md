# Ask AI evaluation

An ignored test asks a real local model 113 questions through the same loop as the app, and scores in code what the model
read and what it answered. Run it after changes to the tools, their texts, or the instructions for models.

```sh
cargo test -p resourcemon-desktop -- --ignored --nocapture a_local_model_answers
```

It needs Ollama with `gemma4:12b` and about 2.5 minutes for the development questions and 1.5 for the others on a graphics card with 16 GB.

| Variable | Meaning |
| --- | --- |
| `ASK_MODEL` | Another model of Ollama |
| `ASK_SPLIT` | `development`, which is the default, or `held-out` |
| `ASK_RUNS` | How often each question is asked |
| `ASK_ONLY` | Only these kinds or beginnings of ids, with commas |
| `ASK_LABEL` | The name of the result files in `target/ask-eval` |

## What it measures

- The readings are scripted: a computer whose processor peaked at 96.4% six minutes ago, with saved history, trends, usage and one
  incident. Hardware, startup apps, services, ports, crashes and events come from the real computer, so those questions score mostly
  the choice of the tool.
- Answers that the app gives without a model (`direct.rs`) are left out.
- **Right read:** the model called a fitting tool with fitting arguments, such as the metric and the whole time that was asked for.
- **Right answer:** the text has the values that it must have, none that it must not have, says when a reading is missing, and has no
  number that is in no reading. Units and rounding may differ. Sums and percentages that the model works out count as invented,
  even if they are right.

`development.json` is for improving. `held-out.json` was written before the first measurement and must not be changed or tuned on. Only
its totals should guide work: once its failures have shaped a change, it measures nothing.

## Results, 30 December 2026

`gemma4:12b` (Q4_K_M) in Ollama with a context of 16,384 tokens, three runs. The numbers are sums over the runs.

| Held-out | Asked | Right reads before | after | Right answers before | after |
| --- | ---: | ---: | ---: | ---: | ---: |
| cause | 6 | 6 | 6 | 4 | 4 |
| current | 18 | 15 | 18 | 12 | 18 |
| follow | 15 | 15 | 15 | 14 | 14 |
| general | 3 | 3 | 3 | 3 | 3 |
| json | 3 | 3 | 3 | 0 | 3 |
| language | 18 | 18 | 18 | 17 | 18 |
| machine | 15 | 9 | 15 | 15 | 15 |
| missing | 15 | 9 | 15 | 13 | 15 |
| premise | 6 | 6 | 6 | 6 | 6 |
| recent | 12 | 0 | 12 | 1 | 12 |
| trend | 15 | 12 | 15 | 13 | 14 |
| usage | 9 | 6 | 9 | 6 | 9 |
| **all** | 135 | 102 | 135 | 104 | 131 |

| Development | Asked | Right reads before | after | Right answers before | after |
| --- | ---: | ---: | ---: | ---: | ---: |
| cause | 9 | 9 | 9 | 8 | 8 |
| current | 24 | 16 | 24 | 12 | 24 |
| follow | 21 | 15 | 21 | 16 | 18 |
| general | 6 | 6 | 6 | 6 | 6 |
| json | 6 | 6 | 6 | 0 | 6 |
| language | 15 | 12 | 15 | 11 | 15 |
| machine | 24 | 15 | 24 | 20 | 23 |
| missing | 24 | 15 | 24 | 23 | 24 |
| premise | 12 | 12 | 12 | 12 | 12 |
| recent | 21 | 9 | 21 | 11 | 21 |
| trend | 27 | 27 | 27 | 27 | 27 |
| usage | 15 | 3 | 15 | 5 | 15 |
| **all** | 204 | 145 | 204 | 151 | 199 |

| Over all runs | Before | After |
| --- | ---: | ---: |
| Held-out answers with a number that is in no reading | 18 of 135 | 2 of 135 |
| Development answers with one | 16 of 204 | 2 of 204 |
| Answers with zero for a missing reading | 0 | 0 |
| Median time of a held-out question | 5.5 s | 4.4 s |
| Mean tokens read and written for a held-out question | 7,043 | 10,568 |
| Instructions and tools, for each question | 1.4 KB and by its words: 10.7 KB on average (held-out), at most 18.9 KB | 1.3 KB and 15.3 KB |

Limits of these results:

- One of the two held-out numbers is wrong: 1.9% and 0.7% of the processor were added up to 1.3%. The other is the 1,440 minutes of a day.
  So a model can still calculate wrongly.
- "Is chatterly what is making everything sluggish?" failed in two of three runs. The model reads only the named program, and once left the
  answer open.
- A development question about an earlier difference fails each time although 13.749% is right, because the case expects 14.
- The tools are longer on average than before, and the tokens rose by half. The answers are faster, probably because Ollama keeps the same tools from
  question to question.
- Failures of the development set shaped the changes, so only the held-out result tells about new questions. Both sets have the same author
  and the same scripted computer. Another model, and a computer with other readings, were not measured.
