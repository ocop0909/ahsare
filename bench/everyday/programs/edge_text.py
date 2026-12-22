import textwrap, string
t = "The quick brown fox jumped over the lazy dog and ran far away from the noise."
print(textwrap.fill(t, 30)); print(textwrap.wrap(t, 20)[1]); print(textwrap.shorten(t, 25))
print(textwrap.indent("a\n\nb", "> "), string.punctuation[:4])
print("a-b_c".replace("-", " ").title(), "Hello".swapcase(), "x=1=2".partition("="), "x=1=2".rpartition("="), "a.b.c".rsplit(".", 1))
print("prefix_x".removeprefix("prefix_"), "f.py".removesuffix(".py"), "tEST".capitalize(), "abc".center(9, "*"), "7".zfill(3))
print(f"{1e10:,.0f} {0.5:%} {-5:+} {255:#x} {255:08b} {1234.5678:.3e} {'hi':>5}{'hi':<5}| {3.0} {1e-7} {12345678.9:,}")
print("%05d %-5s| %+.1f %x %%" % (42, "ab", 2.25, 255), "{:>8,}".format(12345), "{0:.1%}".format(0.123))
print("a\tb".expandtabs(4), "ab" * 3, "abc" > "abd", "é".encode("utf-8").decode("utf-8"), len("é".encode()))
