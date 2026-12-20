# Ahsare 0.4, forty-first round: `ahsare prove` follows texts

> **Türkçe özet:** `ahsare prove` artık metinlerin uzunluğunu, listelerin uzunluğu gibi izliyor. Bir metin sabiti, `a + b` birleştirmesi, tek harf `s[i]`, dilim `s[a..b]`, `s.chars` ve `trim()` için uzunluk biliniyor; `s[i]` okumasının metnin içinde kaldığı koşullardan kanıtlanıyor. Böylece metin işleyen fonksiyonlar için "hiçbir girdi hatayla durdurmaz" iddiası verilebiliyor ve `ensures len(result) == len(s) + 2` gibi satırlar kanıtlanıyor. Metin parametresi olan fonksiyonlar da girişte tür sınamasıyla güveniliyor (`type(s) == "String"`). Metnin içeriğine dair satırlar açık kalıp test ediliyor. Yeni rastgele sınama: 1.800 metin programında hiçbir iddia çürütülmedi.

Not released yet: in `main` after 0.4.0-alpha.9.

## Why

Models write a great deal of text handling (padding, wrapping, tokenizing, parsing a line). Until this round `ahsare prove` read a text as a value it knew nothing about: `len(s)` was an unknown that might fail, `s[i]` might fail, `a + b` might fail. So no function that touched a text could be called free of errors, and no line about a text's length could be proved: `pad`, `wrap` or `initials` stayed open however plainly they held.

## What changed (`prove.rs`)

- A text is still a value that is only a name, and the names known to be texts are kept for the unit being read (`texts`). Its length is the uninterpreted length of that name, between 0 and the largest length, and reading it cannot fail.
- Known to be texts: a `Str` parameter, a text literal (its length is its number of characters), a text with `{..}` parts, `a + b` of two texts (the sum of the lengths), `s[i]` of a text (length 1; the position must lie in `-len(s) .. len(s) - 1`, the goal a list read has), a slice `s[a..b]` with whole-number or left-out ends (never an error: the ends are clamped; never longer than `s`), `s.trim()` (never longer), `s.upper()` and `s.lower()` (a length of their own: `"ß".upper()` is `"SS"`), the value of a function declared or seen to return a text.
- `s.chars` is a list as long as `s`; `contains`, `starts_with` and `ends_with` with a text argument cannot fail. Any other method of a text is read as before (it may fail, nothing is known of its value).
- A value changed in a loop keeps being known as a text at the loop's head.
- A declared `Str` parameter or return is met only by a value known to be a text (it was met by anything before, because nothing was assumed of it). So a call that passes something else, or a `-> Str` function that returns something else, keeps the program from being trusted as a whole.
- A function trusted per function (docs/DESIGN_V37.md) now also tests a `Str` parameter on entry: `type(s) == "String"` (the same name in the C runtime of `ahsare build`).
- The hint under an open line says that lengths and positions of texts are followed and what a text holds is not.

## Measured

- Nine text functions written for the round (counting a character, finding a space, counting words, padding without a loop line, initials, the last character, the middle, wrapping in brackets, counting vowels): `main` proved three and called none free of errors; now eight are proved and seven are free of errors. The padding loop without an `invariant` line stays open with the hint to write one (with `invariant len(out) >= len(s)` it is proved), and the vowel count is proved but not free of errors: it asks `"aeiou".contains(ch)` of an element of `s.chars`, which is not known to be a text.
- The 45 files of `ahsare-dream/prove-corpus` give the same reports as before apart from the wording of the hint.

## Tests

- `crates/ahsare-lang/src/v41_tests.rs`: lengths of joined, sliced and single characters proved; the empty text found to break `s[0]`; a loop over the positions of a text and a padding loop free of errors; a `-> Str` function that returns a whole number keeps the program from being trusted; a `Str` parameter given a whole number runs every check.
- `crates/ahsare-lang/src/prove_text_fuzz_tests.rs`, new random test: two functions of 2 to 5 statements over two texts and a whole number (joins, positions, slices, `upper`, `trim`, `{..}` texts, loops over positions, `contains`, `len(x.chars)`), guessed `ensures` lines. Every proved line and every "free of errors" claim is tried with 300 calls on texts with spaces, `é` and `ß` and the empty text; the program as a whole is run with and without the checks of its proved lines, half the time with a whole number or a list passed for a text. Seeds 1, 7 and 99 at 600 programs: 1,978 lines proved, 1,206 functions free of errors, 5,400 whole runs compared (477 with checks left out, 3,222 with an entry test), no claim refuted and no run changed.
- `skills/ahsare/references/proving.md` has a section on texts whose programs the skill test proves.

## Later in the round: the characters of a text

- An element of `s.chars` is known to be a text of length 1 (the list remembers that its elements are characters, as a list of whole numbers remembers that its elements are numbers). A list made from it by `sorted`, `reversed`, `sort`, `reverse`, `pop` or `remove` keeps that; a write, `push` or `insert` of anything makes it a list of unknown elements again, as before.
- `for ch in s` over a text walks the characters of `s`, read as `for ch in s.chars` (it was read as a loop over something unknown, so it might fail and nothing in it was followed). The loop's position counter is there as for a list, so a count bounded by `len(s)` is proved without an `invariant` line.
- The values the search for an input starts with now hold `"Straße"`: a line that needs a character's `upper()` to stay one character long is refuted with `"ß"`. Before, 300 calls on texts without `ß` found no counterexample and the line stayed open.
- Measured: of four tokenizing functions (count digits through `.chars`, count spaces with `for ch in s`, the first word, shouting), two were proved and free of errors before; now all four are. The vowel count of the nine functions above is now free of errors too, so eight are proved and eight free of errors. The 46 files of `ahsare-dream/prove-corpus` give the same reports apart from that one function (`no_error` now true), in the same time.
- Tested: two tests in `v41_tests.rs` (characters are texts of length 1, through `.chars`, `for ch in s` and `cs[0]`; `"ß".upper()` refutes a line that needs length 1). The random text test also writes `for ch in x` and `for ch in x.chars` loops with `len(ch)`, `ch[0]`, `contains(ch)` and `ch.upper()`; seeds 1, 7 and 99 at 600 programs: 1,872 lines proved, 1,210 functions free of errors, 5,400 whole runs compared (424 with checks left out, 3,095 with an entry test), nothing refuted.

## Later in the round: what text methods give

- `s.find(t)` of two texts cannot fail; its value is -1 or a place where `t` fits: `0 <= r` and `r + len(t) <= len(s)` (counted in characters, as the interpreter and `ahsare build` count).
- `s.count(t)` cannot fail and lies in `0 .. len(s) + 1` (the empty text fits around every character).
- `s.split()` and `s.lines()` cannot fail; they give a list of texts no longer than `s` has characters, and an element read from it is known to be a text. Later in the round: an element is also known to be no longer than `s` (the list remembers which text it was cut from), and `s.split(sep)` of two texts cannot fail and gives at most `len(s) + 1` pieces, at least one when `sep` is not empty (the empty separator splits at white space, as `split()` does), each no longer than `s`. So `line.split(",")[0]` is proved free of errors. The random text test then also writes `len(x.split(y))` and loops over the pieces of `split()`, `lines()` and `split(y)` reading `len(w)`, `w[0]` and the last piece; seeds 1, 7 and 99 at 600 programs: 1,933 lines proved, 1,123 functions free of errors, 5,400 whole runs compared, nothing refuted.
- `reversed(s)` of a text is a text as long as `s`; `sorted(s)` is the list of its characters, as many as `len(s)`. Neither can fail, and neither can `sorted` or `reversed` of a list of whole numbers or of characters (they could fail only on elements that cannot be put in order).
- `sep.join(xs)` of a list of texts or characters is a text. It may fail (a joined text has a size limit); with characters and a separator whose length is a known number `k`, its length is 0 for no elements and `len(xs) * (1 + k) - k` otherwise, so `" ".join(s.chars)` is proved to be `2 * len(s) - 1` long.
- Measured: ten functions written for this part (the first space, the text before a colon, a key's place, word count, the longest word, two reversals, spacing out the letters, sorted letters, counting a pair): `main` proved one, now all ten are proved and nine are free of errors (the join is not). The file is `text_methods.ahs` in `ahsare-dream/prove-corpus`, whose other 46 files give the same reports as before.
- Tested: two more tests in `v41_tests.rs`, one of them a join whose claimed length is wrong and is refuted. The random text test also writes `find`, `count`, `len(x.split())`, `len(x.lines())`, `len(sorted(x))`, `reversed(x)` and joins of `.chars`, `sorted(x)` and `.split()`, on texts that may hold line breaks; seeds 1, 7 and 99 at 600 programs: 1,962 lines proved, 1,063 functions free of errors, 5,400 whole runs compared (457 with checks left out, 3,185 with an entry test), nothing refuted.

## Left open

- What a character is: `s[0] == "a"` is a fact about a name, nothing more.
- `replace` and `repeat` give values about which nothing is known.
- A comparison of two texts (`a < b`) is read as possibly failing.
