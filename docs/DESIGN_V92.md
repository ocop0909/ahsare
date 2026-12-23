# Ahsare 0.4: any command can be taken back

> **Türkçe özet:** `ahsare undo` şimdiye kadar yalnız Ahsare programının kendi yaptığını geri alıyordu. `ahsare do <komut>` ile artık `rm`, `git`, `npm` gibi her programın proje klasörüne yaptığı geri alınır.
> - `ahsare do rm -rf src`, sonra `ahsare undo`: klasör bayt bayt geri gelir. `git reset --hard`, `git clean -fdx` ve silinen `.git` dahil.
> - Komut aynen çalışır: çıktısı, girdisi ve çıkış kodu değişmez.
> - İlk seferde projenin bir kopyası alınır, sonra yalnız değişenler.
> - **Sınır:** yalnız proje klasörü korunur. Klasör dışına yazılan, internete gönderilen ve uzaktaki veritabanı geri gelmez.

First released in 0.4.0-alpha.11.

## Why

An agent's most dangerous line is seldom a script. It is `rm -rf`, `git reset --hard`, `git clean -fdx`, or a build tool that writes over what was there. docs/DESIGN_V68.md could only name such programs, not take back what they did.

## What there is

```text
$ ahsare do git clean -fdx
ahsare do: 0 new, 0 changed, 3 removed; `ahsare undo 12` takes it back
$ ahsare undo
undone 12: 3 changes
```

- `ahsare do <command>...`; one argument with a space in it is a line for the shell (`ahsare do "make && make install"`).
- The folder that is held is the project: the nearest folder with `.git` in it, or the current one. `--in DIR` names another. A home folder or `/` is refused.
- `undo`, `redo` and `history` are those of every run. A file changed since stops the undo with its name.
- Input, output and exit status are the command's own. One line on standard error says what changed; a command that changed nothing says nothing.

## How

Before the command starts, `disk/whole.rs` lists the folder and copies the files whose size, times, number or mode differ from the last time it looked; the copies stay beside the runs. After the command it lists the folder again and writes the difference as the steps of an ordinary run.

- A file changed less than two seconds before it was looked at is compared by content, since its time cannot be trusted.
- A folder that is new as a whole is one step: the undo moves it away.
- What is needed to compare is on the disk before the command starts, under a lock. A run that is killed is settled by the next `ahsare do`, `undo` or `history`.
- Links are not followed, so nothing outside the folder is copied or touched.

## What it costs

On a GitHub Linux machine, a folder of 40,000 small files (`bench/undo/do_speed.py`), for a command that does nothing: 1.7 s the first time, about 0.5 s once the copies stand. A second run within seconds of the files being made copies again those whose times cannot be trusted yet.

## Limits

- **Outside the folder** nothing is held: `rm -rf ../other`, a global `npm install -g`, `/etc`.
- **Network, databases, other machines** are not taken back.
- **Space.** The copy takes about as much room as the project, up to 2 GiB (`AHSARE_DO_LIMIT_MB`); past that the largest files are left out, and it is said before the command starts. 100 runs are kept, up to 4 GiB.
- What others change in the folder while the command runs counts as the command's.
- On Windows a program that writes other bytes of the same length and puts the old time back is not noticed.
- Times, owners, extended attributes and hard links are not restored.
