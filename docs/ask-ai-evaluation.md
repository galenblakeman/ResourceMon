# Ask AI evaluation

An ignored test asks a real local model 252 questions through the same loop as the app, and scores in code what the model
read and what it answered. Run it after changes to the tools, their texts, or the instructions for models.

```sh
cargo test -p resourcemon-desktop -- --ignored --nocapture a_local_model_answers
```

It needs Ollama with `gemma4:12b` and about 3 minutes for the development questions, 1.5 for `held-out`, 3 for `numbers` and about 1 for each
of the others on a graphics card with 16 GB.

| Variable | Meaning |
| --- | --- |
| `ASK_MODEL` | Another model of Ollama |
| `ASK_SPLIT` | `development`, which is the default, `held-out`, `numbers`, `follow-ups`, `follow-ups-2` or `mixed` |
| `ASK_RUNS` | How often each question is asked |
| `ASK_ONLY` | Only these kinds or beginnings of ids, with commas |
| `ASK_LABEL` | The name of the result files in `target/ask-eval` |
| `ASK_AGAIN` | Judges the saved answers of `ASK_LABEL` again, without asking. Use it after a change to the scorer |

## What it measures

- The readings are scripted: a computer whose processor peaked at 96.4% six minutes ago, with saved history, trends, usage and one
  incident. Hardware, startup apps, services, ports, crashes and events come from the real computer, so those questions score mostly
  the choice of the tool.
- Answers that the app gives without a model (`direct.rs`) are left out.
- **Right read:** the model called a fitting tool with fitting arguments, such as the metric and the whole time that was asked for.
- **Right answer:** the text has the values that it must have, none that it must not have, says when a reading is missing, and has no
  number that is in no reading. Units and rounding may differ, and whole numbers up to 12 are not questioned.
- **Sums, differences and shares** count as right if they follow from amounts that stand beside them in the answer, or from the processes or
  programs that it names. Among hundreds of readings some two add up to almost anything, so amounts from elsewhere do not count.
  1.9% and 0.7% are 2.6%, and 1.3% fails.

`development.json` is for improving. The others were written before their first measurement and must not be
changed or tuned on. Only their totals should guide work: once their failures have shaped a change, they measure nothing.
`numbers.json` has 54 questions about totals, changes, several readings, causes and chats, also in other languages. `mixed.json` has 30 of the
same mix. `follow-ups.json` and `follow-ups-2.json` have 20 chats each, whose last question is worked out from the answers before. The failures of
`numbers`, `follow-ups` and `follow-ups-2` have shaped the number check, so for it they measure nothing any more.

## Results for numbers, 30 December 2026

The same model, three runs before and after these changes: totals, differences, percentages and GiB in the shared results, filters with several
names, a check of the numbers in a finished answer, and an instruction to give shares in percent. The number check was improved after
these runs; see below. The numbers are sums over the runs.

| New held-out (`numbers`) | Asked | Right reads before | after | Right answers before | after |
| --- | ---: | ---: | ---: | ---: | ---: |
| change | 24 | 22 | 23 | 22 | 24 |
| chat | 24 | 24 | 24 | 24 | 22 |
| language | 24 | 24 | 21 | 21 | 21 |
| missing | 9 | 9 | 9 | 8 | 9 |
| multi | 27 | 26 | 25 | 19 | 22 |
| total | 33 | 33 | 33 | 28 | 32 |
| why | 21 | 20 | 19 | 18 | 20 |
| **all** | 162 | 158 | 154 | 140 | 150 |

| Development, with 15 new questions | Asked | Right reads before | after | Right answers before | after |
| --- | ---: | ---: | ---: | ---: | ---: |
| arithmetic | 45 | 45 | 45 | 43 | 45 |
| cause | 9 | 9 | 9 | 9 | 9 |
| current | 24 | 23 | 24 | 24 | 24 |
| follow | 21 | 21 | 20 | 21 | 21 |
| general | 6 | 6 | 6 | 6 | 6 |
| json | 6 | 6 | 6 | 6 | 6 |
| language | 15 | 15 | 15 | 15 | 15 |
| machine | 24 | 24 | 24 | 24 | 24 |
| missing | 24 | 24 | 24 | 23 | 24 |
| premise | 12 | 12 | 12 | 12 | 12 |
| recent | 21 | 21 | 21 | 21 | 21 |
| trend | 27 | 27 | 27 | 27 | 27 |
| usage | 15 | 15 | 15 | 15 | 15 |
| **all** | 249 | 248 | 248 | 246 | 249 |

| Over all runs | New held-out before | after | Development before | after |
| --- | ---: | ---: | ---: | ---: |
| Answers with a number that is in no reading | 12 | 3 | 2 | 0 |
| Answers with zero for a missing reading | 1 | 0 | 0 | 0 |
| Answers that the number check questioned | – | 21 | – | 6 |
| Of those, with a right number questioned (false alarms), judged by hand | – | 7 | – | 1 |
| Mean tokens read and written for a question | 11,675 | 12,927 | 10,813 | 11,250 |
| Median time of a question | 5.3 s | 7.4 s | 4.4 s | 5.0 s |

The median times are from different hours, and the computer was not equally fast in them. Asked in turns on the new questions, the app took 6.5 and 5.9 s before,
and 5.3 and 7.0 s after, so it is not slower.

**Not reached:** no kind was to get worse, and `chat` lost two answers.

### False alarms of the number check

They were to stay under 2% of right answers, and were 7 of 150 (4.7%) at first. The check compared only amounts within the new answer, so in
"How many degrees cooler is it now?" the right 25 °C had no source. It now also uses the amounts of the last three answers of the chat, rates over a minute, an
hour or a day, and times of several parts, such as 1 hour and 9 minutes. After each change it was asked new questions that had been written and committed
before it. Alarms were judged by hand, over three runs each:

| Questions | Number check | Right answers | False alarms |
| --- | --- | ---: | ---: |
| `follow-ups` | first version | 48 of 60 | 13 |
| `follow-ups` | with the earlier answers | 48 of 60 | 6, all about rates |
| `follow-ups-2`, 8 of 20 about rates | with rates too | 53 of 60 | 3, all about rates |
| `mixed`, the usual mix | finished | 81 of 90 | 1 (1.2%) |

In questions about rates a right number can still be questioned more often than that.

The finished app was then asked the older sets again, whose questions were known by then. There was no false alarm in either.

- Development: 247 of 249 right answers and all 249 right reads. No kind was below the start.
- `numbers`: 146 of 162 right answers, after 140 at the start and 150 above. 7 answers had a number that is in no reading, after 12 and 3. `chat` had 23, `multi` 18 and `why` 17, each one below the start.
  Three of the answers to `why` only failed because they say "30 minutes ago" for half an hour, which the scorer does not know. Runs differ by a few answers, so one
  more or less says little.

How the scorer changed: after the first runs it still rejected right answers of the development set, such as negative differences, 2,311 % in
German and 50 for 50.5, and excused 24% because the question had 24 hours in it. Each fix came from a development answer. The saved answers of before were then
judged again, so both columns have the same rules. By its first version the new held-out answers of before were right in 123 of 162,
and by the last in 140. That difference is no progress of the app.

What still fails:

- **A right number of the wrong thing (model).** 216,000 seconds are in the readings, but of all programs and not of the two that were asked for. The
  same goes for the peak of a drive that is given as its present value, and for C: instead of D:. The check could not see that. Since
  30 December 2026 it does, if the sentence says it plainly. The models were not measured again since.
- **One question got worse (prompt or tools).** For a share of the memory in use, asked in Chinese, the model now reads the program but not the
  whole. It was right in all three runs before and in none after, while other languages gained as much. The same question in English
  is right each time. The cause was not looked for, because the new set must not be tuned on.
- **Not reading enough (model).** Vague questions, about the night or about a moment of stuttering, sometimes get no fitting reading.
- **Long chats (model).** In the third question of a chat the model sometimes no longer knows which programs were compared.
- **Dividing by a rate (model).** "In how many hours is the drive full?" was wrong in two of three runs, by up to 32 times. The check named both.
- **Half an answer (model).** Asked what would be free without a program, in French, the model tells only what the program holds. Asked for a program's
  portion of the present processor load, it gives the share of the whole processor.

So the limit is now mostly the model: it calculates wrongly in its first answer to most of these questions, and the check lets it correct
that. The check found a real error in 15 answers of the new set, and 12 of them were right after the correction.

A model can also make up numbers without having read anything. That happened once in development, for a question that wanted only JSON. It is
now asked to read. The case did not come back in ten more tries, so only scripted tests show that this works.

Online models were not measured. Their answers are checked since 30 December 2026, but not corrected. The set has one author, one scripted computer and one model.

## Results for choosing tools, 30 December 2026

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
  See the results for numbers above.
- "Is chatterly what is making everything sluggish?" failed in two of three runs. The model reads only the named program, and once left the
  answer open.
- A development question about an earlier difference fails each time although 13.749% is right, because the case expects 14.
- The tools are longer on average than before, and the tokens rose by half. The answers are faster, probably because Ollama keeps the same tools from
  question to question.
- Failures of the development set shaped the changes, so only the held-out result tells about new questions. Both sets have the same author
  and the same scripted computer. Another model, and a computer with other readings, were not measured.
