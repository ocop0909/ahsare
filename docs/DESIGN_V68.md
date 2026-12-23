# Ahsare 0.4: a program that can be taken back

> **Türkçe özet:** Bir yapay zekânın yazdığı betiği çalıştırmanın asıl riski yavaşlığı değil, dosyalara yaptığıdır. Artık her Ahsare programının dosyalara yaptığı iş önceden görülebilir ve sonradan geri alınabilir.
> - `ahsare plan betik.py` programı baştan sona çalıştırır ama hiçbir dosyaya dokunmaz: program kendi değişikliklerini görür, disk görmez. Sonunda neyin oluşacağı, değişeceği (satır satır) ve silineceği yazılır. `ahsare apply` tam olarak o planı uygular; dosyalar o arada değiştiyse uygulamaz.
> - `ahsare undo` son çalıştırmanın dosyalara yaptığını geri alır, silinen klasörler dahil. `ahsare redo` geri almayı geri alır. O dosyalara sonradan dokunulduysa durur ve hangileri olduğunu söyler.
> - `ahsare atomic betik.py`: program hata verirse dosyalarda iz bırakmaz.
> - `with transaction():` aynı sözü dilin içinde verir: blok ya bütünüyle olur ya hiç olmaz.
> - **Sınanması:** rastgele üretilmiş 3.000 dosya programının her birinde geri alma klasörü bayt bayt eski haline getirdi, planın uygulanması da programın kendisiyle aynı sonucu verdi.
> - **Sınır:** programın başlattığı başka programların (`git`, `rm`) yaptıkları geri alınmaz; plan onları hiç başlatmaz ve bunu yazar. Onlar için `ahsare do` var ([DESIGN_V92](DESIGN_V92.md)).

First released in 0.4.0-alpha.10.

## Why

People let a model write a script and then hold their breath. The script is right most of the time; when it is not, `shutil.rmtree` has no second chance, and a program that stops halfway leaves half its work. The usual answers stand outside the language: a container, a commit before every run, a person who reads each line. Here the language itself answers, because every file a program touches goes through a few functions of its runtime.

## What there is

| Command | Does |
| --- | --- |
| `ahsare plan <program>` | runs the program to its end and touches no file; prints what it would create, change (the lines) and remove |
| `ahsare apply [N]` | carries out the last plan, or plan N, all or nothing |
| `ahsare undo [N]` | takes back what the last run, or run N, did to files |
| `ahsare redo` | takes back the last undo |
| `ahsare atomic <program>` | runs it; if it fails, its changes to files are taken back |
| `ahsare history [N]` | the runs that changed files |

`<program>` is a file, `-c "..."`, `-` or `py ..`, as for `ahsare` itself.

```text
$ ahsare plan cleanup.py
done
--- plan 1: 3 changes, nothing on the disk is touched
  ~ conf.ini  +1 -1
    @@ line 1
    -port = 80
    +port = 9090
  - node_modules  folder, 41327 files
  + out/report.txt  2 lines
Carry it out: ahsare apply 1
```

In the language:

```python
from ahsare import transaction

with transaction():
    shutil.rmtree("build")
    generate("build")          # an error here, and the old build is back
```

A transaction inside another is part of it. A program that ends inside one (`sys.exit`, an error no `try` takes) has not finished it, so it is taken back. Only files are: the program's own variables keep their values.

## How

`disk.rs` holds every operation on files the runtime has. It works in one of three ways.

- **A journal**, for every plain `ahsare run`. Before a change, the step that reverses it is written to a log in the run's folder (`~/.local/share/ahsare/runs/N`, readable by its owner only): the file did not exist; it held this (a copy); it was this long (for a file that is only added to); it came from there. A removed file or folder is not deleted but moved into the run's folder, which costs the same for one file and for forty thousand. The log is written first, so a run that is killed can be undone too.
- **A plan.** Changes go to a layer in memory, and every read looks there before the disk. A program that writes a file, lists the folder and reads the file back sees what it would see.
- **Nothing**, for hosts that ask for none and with `AHSARE_UNDO=0`.

`undo` reads the log backwards through the same functions, so it is a run with a journal of its own; that is all `redo` is. Before it starts, the state the run left behind is compared with what is there now. A file changed since stops the undo with its name, and `--force` overrides that. `apply` compares the files a plan was made from in the same way.

A folder `tempfile` makes is the run's own, and what happens there is not logged.

## Limits

- **Other programs** (for these there is `ahsare do`, [DESIGN_V92](DESIGN_V92.md)). What `subprocess.run(["git", ..])` does to files is beyond the journal. `undo` lists the programs that ran. A plan does not start them: the call is an error the program can catch, the plan says so, and `apply` refuses such a plan because it is not the whole program. `ahsare plan --commands` starts them, on the real disk.
- **Network, time, other processes** are not taken back, and a plan is no security boundary: it holds back the program's own file operations, not a hostile program. For that there is `--sandbox`.
- **Space.** The last 100 runs are kept, up to 4 GiB of copies, and one run copies at most 1 GiB. A file past that is changed all the same, and `history` marks it as lost. The copies are of your files: `ahsare history clear` removes them.
- Permissions are restored; the time a file was last changed is restored for moved and removed files only. Hard links and special files are treated as plain ones.
- A built program (`ahsare build`, `run --native`) writes to files directly and keeps no journal. `ahsare run` never hands a program that writes files to its built form.

## Checked

- `way_back_cli.rs` makes programs of three to twelve random changes (write, add, remove, move, copy, folders and whole trees, a quarter of them in transactions, half of those failing) on a random folder. For each: undo gives the folder back to the byte, planning it touches nothing and prints what running it prints, and applying the plan gives the folder that running it gives. 3,000 programs, 0 different; 100 of them run in CI.
- The same test found two faults before any of this was merged: `shutil.move` left folders behind that no log knew of, and `shutil.copy(a, a)` emptied the file, in `main` since docs/DESIGN_V64.md. Copying a file onto itself is an error now, as in Python.

## What it costs

On one Linux x86-64 machine: writing 20,000 lines to one file, no difference that could be told from noise (about 0.17 s with and without). Writing over 2,000 small files, about 0.15 ms more for each, for its copy.

## Not new

Transactional file systems, `git stash`, Terraform's plan and apply, and copy-on-write layers each do a part of this. What is here: it is the language's own, needs nothing installed or set up, and covers a script nobody prepared for it.
