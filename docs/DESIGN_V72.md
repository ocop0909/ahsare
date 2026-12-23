# Ahsare 0.4: a failed run is gone on with, not begun again

> **Türkçe özet:** Bir betik üç dakikalık işin ardından son satırında hata verirse, düzeltildikten sonra baştan başlar: depoyu yeniden indirir, testleri yeniden çalıştırır, dosyaya aynı satırı ikinci kez ekler. Artık `ahsare resume betik.py` düzeltilmiş programı kaldığı yerden sürdürür.
> - Program yine ilk satırından çalışır, ama önceki çalıştırmada sorduğu her şeyin (bir komutun çıktısı, bir dosyanın içi, saat, rastgele sayı) yanıtını hazır alır. Komutlar yeniden çalışmaz, dosyalar ikinci kez değişmez, `sleep` beklemez.
> - Düzeltilmiş program başka bir şey sorduğu anda gerçek çalışma başlar. Diskteki dosyalar önce tam o noktadaki hallerine döner.
> - Başarısız olan son komut yeniden denenir. Arada elle değiştirilen bir dosya yeniden okunur. Öldürülen (zaman aşımına uğrayan) bir çalıştırma da sürdürülebilir.
> - **Sınanması:** rastgele üretilmiş 1.000 betik rastgele bir satırda durduruldu, düzeltildi ve sürdürüldü. Klasör, düzeltilmiş programın baştan çalışmasıyla aynı kaldı.
> - **Sınır:** ayrılma noktasından sonraki bir komutun kendi yaptığı geri alınmaz; hangileri olduğu yazılır.

First released in 0.4.0-alpha.10.

## Why

A model writes a script of twelve steps. Step nine has a wrong key. The model mends one line, and steps one to eight run again: the clone, the build, the request that must not be sent twice, the line appended a second time. People solve this by splitting scripts into pieces and carrying state between them by hand, which costs a model tokens and turns, and costs everyone the minutes.

```text
$ ahsare job.py
error: Key `m` not found in map
  --> job.py:10
   = resume: 2 commands (181.4 s) need not run again: mend the program, then `ahsare resume <program>`
$ ahsare resume job.py
resume: 2 commands of the run before were not run again (181.4 s); the last: pytest -q
total 7
```

`<program>` is a file, `-c "..."`, `-` or `py ..`, as for `ahsare` itself, and need not have the same name. `ahsare resume N ..` names the run.

## How

A program's own arithmetic is quick and gives the same result every time. What is slow, or must not happen twice, lies outside it, and all of that passes through one function (`around` in `tape.rs`). While a run is journalled (docs/DESIGN_V68.md), each question the program asks of the world is written down with its answer.

`resume` runs the mended program from its first line. While its questions are those of the run before, in the same order with the same arguments, it gets the same answers:

- a command is not started, and its output and status are what they were;
- a change of a file is not made again;
- the clock, the keyboard and the start of a random row say what they said; `sleep` does not wait;
- a file or folder is as it was, unless someone changed it since: then it is read again, and from there everything is real.

At the first question that differs the program is on its own. The files are first taken back to where they stood then: the journal's steps since the last command are reversed and the changes that still apply are made once more. The two runs are one in `ahsare history`, and `ahsare undo` takes both back.

Where the last command failed, that command is tried again. If the mended program stops even earlier, nothing is lost and it can be mended again. A run that was killed can be gone on with from its last finished command.

## Checked

`bench/everyday/resume_fuzz.py` makes scripts that write, append, move, copy and remove files and start commands, stops them with an error at a random line, mends them in one of three ways and resumes them. The folder must be the one a fresh run of the mended script leaves, and with the error merely taken out no command may have run twice. `resume_cli.rs` holds the cases above.

The random test found one fault before this was merged: a second change of the same file since the last command has no step of its own in the journal, so the file was not taken back.

## Limits

- **What a command did past the point where the programs part stays**, as with `undo`. The message names those commands.
- A command's hidden inputs are not known: a file it reads that is not one of its arguments may have changed. Files given as arguments are looked at (`python3 step.py` runs again when `step.py` was mended).
- Long computation inside the program is done again.
- `with transaction():` and `tempfile` folders end what can be resumed; the run goes on from before them.
- 100,000 questions and 64 MB of answers are kept for one run. Only the interpreter keeps them, which is what runs every program that changes files.
- The answers lie in the run's folder with the copies of files, readable by its owner only, until the run ends well or `ahsare history clear`.
