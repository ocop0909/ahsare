# DESIGN V200: `self.p.x` read by machine code in one step

> **Türkçe özet:** Bir nesnenin alanındaki nesnenin alanı (`self.p.x`) artık makine kodunda tek adımda okunuyor: iç nesne geçici bir yere alınmıyor, şekli bulunduğu yerde sınanıyor.
> - **Ölçülen.** bench/pyspeed/made_objects.py 73 → 64 ms (Python 61); komut sayısı 847M → 741M.
> - **Sınır.** Yalnız alanı bir sayı, Bool veya ondalık olan iç alan; iç nesneye yazmak (`self.p.x = 1`) eskisi gibi.

Not released yet: in `main` after 0.4.0-alpha.13.

## What was slow

`self.p.x` is two instructions: `Field { dst: t, a: self, name: p }` takes the inner record
into a temporary, and `Field { dst, a: t, name: x }` reads its field and lets the temporary
go. Machine code read a field of a place's record itself when the field held a number
(DESIGN_V189), but the inner record is no number: both instructions went to `vm.rs`'s fast
case, which cloned the inner record into the temporary (a count up), read the field and
dropped the clone (a count down). `bench/pyspeed/made_objects.py`, whose bodies step
`self.p = Vec2(self.p.x + 1, self.p.y + 2)`, spent 139M of its 847M instructions there.

## What changed

`vmjit_cg.rs`, `nested_field`: when the next instruction reads a field of the temporary the
first one fills, and the records the place held when the list was compiled give the inner
record's shape (`Meta::shapes2`, per place and field), the pair is one step. The place's
record and its shape are tested as before (`record_of`), then the inner value's tag and
shape where it lies in the outer record's values, then the field's tag; the number is read
from there. The temporary is never filled. Every test is made in the first instruction's
name (guesses 3 to 5 are the inner record's), so a wrong one leaves before either
instruction has run, and the list is compiled again without the pair.

## Measured

`bench/pyspeed/made_objects.py`, wall ms, least of 9: 72.8 → 63.5 (Python 60.8).
Instructions (callgrind, one core): 847M → 741M; `vm.rs`'s field fast case 139M → 54M.

## Checked

- 400 random programs of classes whose fields hold records, numbers, texts and `None`,
  with fields set to records of another class (the same field names in another order),
  to numbers and to `None`, inner fields changed through the outer record and through a
  second name, and `AttributeError`s caught: none prints anything other than main does,
  without machine code, with machine code from the first pass and by default.
- The full bench survey with `bench/parallel`: same output.
- `v200_tests.rs`.

## Left

- A store into an inner record (`self.p.x = 1`) and an inner field that holds a record or a
  text still take `vm.rs`'s fast case.
