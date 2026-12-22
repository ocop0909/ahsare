import textwrap, string, shutil, tempfile, os
print(textwrap.dedent("""
    a
      b
""").strip())
print(string.ascii_lowercase[:3])
d = tempfile.mkdtemp()
shutil.copy("data/a.txt", os.path.join(d, "b.txt"))
print(os.listdir(d)); shutil.rmtree(d); print(os.path.exists(d))
