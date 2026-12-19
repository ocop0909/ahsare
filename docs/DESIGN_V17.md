# Ahsare 0.4, seventeenth round: tapes, or a script that does not ask twice

> **Türkçe özet:** Bir yapay zekâ betiği ilk seferde nadiren son hâlini alır: çalışır, bir satırı düzeltilir, yeniden çalışır. Her yeniden çalıştırma sunucudaki bütün çağrıları baştan yapıyordu.
> - **Yapılan.** `ahsare run --tools t.json --record is.tape betik.ahs` betiğin yaptığı her araç çağrısını ve cevabını bir dosyaya yazar. `ahsare run --replay is.tape betik.ahs` betiği o cevaplarla, hiçbir sunucuyu başlatmadan çalıştırır. Betik değişmiş olabilir: cevaplar sıraya göre değil, aracın adı ve parametreleriyle bulunur. `--tools` da verilirse yalnız bantta olmayan çağrılar sunucuya gider.
> - **Ağ geçidinde kendiliğinden.** Model `ahsare_run` ile bir betik çalıştırıp sonra betiği değiştirirse, az önce okunanlar yeniden sorulmaz (iki dakika boyunca). Aynı betik bir daha çalıştırılırsa ya da `"fresh": true` verilirse her şey yeniden sorulur; bir değişiklik gerçekten yapıldığında eski cevapların hepsi atılır.
> - **Ölçülen.** On üçüncü turda modellerin yazdığı on betik, çağrı başına 100 ms süren sunucuda: ilk çalıştırma 0,44 ile 3,4 saniye (203 çağrılık iş 3,4 s; aynı işin Python betiği 22,8 s), banttan ikinci çalıştırma 4 ile 8 milisaniye ve sunucuya sıfır çağrı. Ağ geçidinde değiştirilmiş betiğin ikinci çalışması 5 ile 17 milisaniye, sıfır çağrı.
> - **Doğruluk.** 300 rastgele betik canlı, banttan ve bantla birlikte sunucuyla çalıştırıldı: çıktı, hata raporu ve çıkış kodu üçünde de aynı; banttan çalışırken sunucu hiç başlamadı.
> - **Sınır.** Bant, kaydedildiği andaki cevapları verir; sunucudaki veri o arada değiştiyse bunu göremez. Bu yüzden kayıt ve oynatma açıkça istenir, ağ geçidindeki süre kısadır ve kapatılabilir.

Not released yet: in `main` after 0.4.0-alpha.8.

## Why

The sixteenth round's reading found that for a language a model does not know, cost sits in the rounds of running, reading the error and running again, and in waiting. Read-ahead (docs/DESIGN_V16.md) shortened the wait inside one run. This round is about the runs after the first. In the thirteenth round's trial the ten Ahsare sessions ran their scripts two to five times each, and every run asked the server for everything again: 157 of the 787 calls the server got repeated a call the same session had made before.

A tool script has two properties that make the repeat avoidable without a word in the program: `tool` is its only way out, and the host knows which tools only read. So the host can keep what came back and give it to the next run.

The idea is old in other clothes, and three were read for this round. Agent VCR is a proxy that stands between an MCP client and a server, saves each exchange to a cassette and later plays the server's part, with five ways of matching a request (exact, by method, by method and parameters, by a subset of them, in order). Docker's cagent records a whole agent session, model calls included, to a YAML cassette and replays it. Temporal keeps a workflow's history and replays the workflow's code against it; a command that does not match the next recorded event is a non-determinism error. All three either sit outside the program as a separate tool, or expect the program to make the same calls in the same order. Here the runner of the language does it, answers are found by what was asked and not by when, so a script that was changed still finds them, and the runner knows a read from a change, which decides what may be reused. No code was taken from any of these projects.

## What is added

**Recording.** `ahsare run --tools t.json --record run.tape s.ahs` runs as before and writes a tape: every call a tool answered, with its answer or its error message, in the order the script made them. A run that fails is recorded too; its answers are what the fixed script needs.

**Replaying.** `ahsare run --replay run.tape s.ahs` runs a script with no server. Nothing is started, nothing leaves the machine. Each call is answered from the tape.

- An answer is found by the tool's full name and the exact arguments. The script may have changed: other order, fewer calls, the same call more often.
- When the tape holds the same call several times (a read, a change, the read again), the answers are given out in the tape's order, and the last one again to every call after it.
- A call the tape does not hold stops the run. Neither `else` nor `try` takes it, because a script that swallowed a missing answer would print a wrong result. The message names the call and how to go on:

  ```text
  error: Tool run stopped: `shop.list_orders` with {"customer":"C3"} is not on the tape `run.tape`
  (it holds 2 call(s), 2 of this tool with other arguments); to ask the servers for what is
  missing, run with `--tools <config.json> --replay run.tape --record run.tape`
  ```

- The tape carries the tools of the servers the recorded run started (name, description, arguments, whether it reads). So a replay checks the script's written-out calls before anything runs, with the same sentences as a live run (`there is no tool ..; closest: ..`).
- Changes follow what the recorded run did: a run that only planned its changes replays as a plan run; a run that carried them out (`--writes allow`, `--apply`) replays their answers from the tape. `--writes` on the replay overrides it.
- `AHSARE_TOOLS` is not used when `--replay` stands without `--tools`: a tape alone is always a run without servers.

**Both.** `--tools t.json --replay run.tape` takes reads from the tape and sends only what it lacks to the servers. A change goes to its server as in any live run, and from then on reads go to the servers too: what the tape holds was read before the change. With `--record` as well, the new tape holds what this run asked.

**In the gateway, by itself.** `ahsare mcp --tools` keeps the answer to every read for two minutes. A run of *other* code is given those answers; the last line of the result says so:

```text
[19 tool calls, 10 answered from a run up to 3 s ago ("fresh": true asks again), 0.1 s]
```

- The same code again asks the servers again: running a script twice means "look again".
- A run that carries out a plan (`apply`) asks again: it must see the servers as they are, and stops if they give other changes than the approved ones.
- `"fresh": true` on `ahsare_run` asks again for everything.
- A change that is carried out throws away every kept answer. A change that is only planned changes nothing.
- Calls that failed are not kept.
- `"ahsare": {"reuse_reads_s": N}` in the tools file sets the time; `0` switches it off. At most 64 MiB of answers are kept.

Read-ahead works with both: a loop's reads that the tape or an earlier run answers are not announced to the server.

**The file.** JSON, one call on a line, so two tapes compare line by line and a tape can sit in a repository as a test's fixed answers:

```text
{"ahsare_tape":1,"writes":"plan","tools":[{"name":"shop.list_orders","read":true,"description":"..","schema":{..}}, ..],"calls":[
{"args":{"customer":"C1"},"result":[{"id":"O1-1","total":527.75, ..}],"tool":"shop.list_orders"},
{"args":{"customer":"C99"},"error":"no customer `C99`","tool":"shop.list_orders"}
]}
```

It holds nothing of the tools file: no command, no key from `env`. It does hold what the tools answered, so it is as private as that data.

## What a replay is and is not

A replay gives the answers that were recorded. It cannot know that the data behind a tool has changed since. That is the point for a test and for reworking a script, and it is why:

- recording and replaying on the command line are asked for, never done silently, and no tool answer is written to disk unless `--record` names the file;
- the gateway's reuse is short, visible in every result, limited to runs of other code, and off for plan runs that are carried out.

A replay is deterministic as far as the script is: the same script and tape print the same. The limits of a live run apply unchanged (number of calls, output size).

## Measurements

**The scripts models wrote, a second time.** The ten Ahsare scripts of the thirteenth round's trial, unchanged, against the benchmark server with 100 ms per call (`bench/toolscripts/time_tape.py`, median of three, seconds; calls the server got in brackets):

| Script | First run (`--record`, read-ahead) | Replay from the tape | Gateway, first run | Gateway, the script with one more line |
| :--- | ---: | ---: | ---: | ---: |
| quarter-A1 | 3.382 (206) | 0.008 (0) | 3.479 (206) | 0.017 (0) |
| kitchen-A1, A2, A3 | 1.148, 1.048, 1.052 (53) | 0.004, 0.005, 0.005 (0) | 1.048, 1.053, 1.050 (53) | 0.006, 0.007, 0.007 (0) |
| top-A1, A2, A3 | 0.547 (28), 0.442, 0.444 (13) | 0.004, 0.005, 0.005 (0) | 0.549, 0.443, 0.443 | 0.006, 0.005, 0.006 (0) |
| close-A1, A2, A3 | 0.846 (16), 0.642 (26), 1.454 (56) | 0.004, 0.004, 0.004 (0) | 0.849, 0.643, 1.351 | 0.006, 0.006, 0.007 (0) |

Every replay prints what its first run printed. The tapes are 15 to 96 kB. For comparison, the sixteenth round measured the same jobs one call at a time: 20.5 s for the quarter job in Ahsare and 22.8 s for the Python script a model wrote for it, each time it runs.

What this does not say: how often a model reruns a script. In the thirteenth round's sessions most repeated calls came from the second run of the *same* script that carries out a plan, which is the case the gateway deliberately asks again. The gain is for the run after a fix, and for a script that is built up in steps.

## Checks

- Command: 5 new tests in `tests/tape_cli.rs` against the demo server with a call log (a recorded run replays with no server and the same report; a reworked script finds its answers; a missing call stops the run and is fetched with `--tools`; changes on a tape; the gateway's reuse, its switches and what a change does to it), and 3 unit tests of the file format.
- 300 random tool scripts (the generator of the sixteenth round: loops, conditions, helper functions, early ends, failing calls, changes between reads; 54 of them end with an error) were run live with `--record` and changes carried out, then from the tape without servers, then with the tape and a fresh server: output, error report and exit status are the same in all three, no server was started in the replays, and the runs with tape and server sent 8,654 calls where the live runs sent 21,896. 120 of them again against a server with a delay: the same.
- 150 of the scripts through the gateway, as they are and then with one more line: the second run prints what the first printed plus that line and plans the same changes; the first runs sent 9,962 calls, the second runs 76 (calls that had failed, which are not kept, and reads sent ahead that no run took).
- The language crate is not touched, so programs without tools run as before.

## Not done

- **A tape for the gateway.** The gateway keeps answers in memory only; it neither writes nor reads a tape file.
- **Lazy servers.** With `--tools` and `--replay` the servers a script names are started even when the tape answers everything.
- **Growing a tape.** `--record` writes what this run asked; answers of the old tape that this run did not ask for are not carried over.
- **`ahsare test` with a tape**, so that a function that calls tools has example lines with fixed answers.
- **Pause and resume**: a script that stops at a change, waits for a person and goes on later from its tape.
- **Comparing two tapes** (`ahsare tape diff`): what a server answers differently today.
- **A trial with models.** No new sessions were run; the numbers are for scripts models wrote before.

## Sources

Read for this round: Agent VCR (dev.to/pramodvoola/introducing-agent-vcr-record-replay-and-diff-mcp-server-interactions-2np0), session recording in Docker's cagent (docker.com/blog/deterministic-ai-testing-with-session-recording-in-cagent), Temporal's event history and replay (docs.temporal.io/encyclopedia/event-history/event-history-python). Agent VCR's `diff` of two cassettes (what a server answers differently now) is not built here; it is on the list. The cost of rerun rounds for agents: arxiv.org/abs/2607.22807, as read in the sixteenth round.
