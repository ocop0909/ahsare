# Ahsare 0.4, thirty-sixth round: proofs of a program that reads its input

> **Türkçe özet:** `ahsare prove` ve `ahsare test` önce programın en üstteki komutlarını bir kez çalıştırır. Bu komutlar hata verirse (okunacak `input.txt` yoksa ya da programın kendi girdisinde bir satır bozuluyorsa) araç yalnızca o hatayı yazıp duruyordu; fonksiyonlar hakkında hiçbir şey söylemiyordu. Girdi dosyası okuyan her program, yani yapay zekânın yazdığı programların çoğu, bu yüzden kanıtlanamıyordu.
> - **Ne değişti.** En üstteki komutlar hata verince program bir kez daha, bu komutlar olmadan başlatılıyor: tanımlar (`fn`, `def`, `model`, `class`, içe aktarmalar) ve hiçbir şey çağırmayan düz değerler (`LIMIT = 3`) kalıyor, satır numaraları değişmiyor. Rapor `note:` satırıyla açılıyor, hatayı ve satırını söylüyor; sonra fonksiyonlar her zamanki gibi kanıtlanıyor ve deneniyor. `--faults` da aynı yoldan gidiyor. JSON raporunda `script_stopped` alanı var.
> - **Örnek.** Beş hatası olan bir deneme programı: önceden `input.txt` yoksa yalnızca `file_read failed`, varsa yalnızca bir döngü satırının bozulduğu çıkıyordu. Şimdi bir saniyede dört fonksiyon için bozan çağrı yazılıyor (`lower_bound([0], 0)`, `sort_in_place([0, -1])`, `partition([0, -1], 0)`, `count_between([0], 0, 0)`).
> - **Sınır.** Kanıtlayıcı en üstteki adları izlemez; böyle bir ada dayanan satır yine açık kalır ve denenir.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

`ahsare prove` and `ahsare test` start the program the way it runs: its top-level statements run once (what they print is dropped), so that the functions can be called with what the script set up. A program written for a task (read `input.txt`, answer, print) does not finish that way when the file is not where the tool runs, or when one of its own lines breaks on its own input, which is exactly the program one wants to prove. The tool printed the script's error and nothing about any function: a model that ran `ahsare prove main.ahs` on its faulty solution learned what `ahsare run` already told it.

## What changed

`contracts::start_for_tests` starts the program for `ahsare test` and `ahsare prove` (and for the changed bodies of `--faults`). When the top-level statements stop with a runtime error (not a parse or check error, and not the step budget, which keeps its own handling), the source is started again with those statements blanked (`without_script`):

- kept: lines of `fn`, `def`, `model`, `class`, `import`/`from`, `view`, `route` (and the Turkish words), decorators, and a top-level assignment `NAME = ...` (also after `let`/`var`) whose line calls nothing (no `(`);
- blanked: every other top-level statement with its indented block and the lines its brackets run over; the line count stays, so every line number in the report is the file's.

The error is kept in the report as `script_stopped` (message and line, relocated into the program's own files when it has imports). The text report opens with `note: the script's own statements stopped at line N (...), so the functions were tried without them`; the JSON report has `"script_stopped": {"message": ..., "line": ...}`. A program whose top-level statements run is started as before, and its report has no note and no field.

## Measured

- The trial program of the next round (five functions with lines, five planted faults): `main` printed only `file_read failed for input.txt` without the file, and only `Invariant broken: ... (line 12)` with it. Now both print the note and a counterexample for each of the four functions whose lines the faults break, in 1.0 s.
- The repository's tests pass unchanged: `ahsare-lang` 473 (6 new), the `prove_cli` tests 9.

## Tests

`crates/ahsare-lang/src/v36_tests.rs`: a script that cannot read its input still has its functions proved and tried (a plain value it sets is there for the calls); a function broken by the script's own call gets its counterexample; a script that runs is used as before; `ahsare test` does the same; what is kept and blanked; a program of definitions only is left alone.
