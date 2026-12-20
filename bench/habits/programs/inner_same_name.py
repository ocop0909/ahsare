def make(kind, word):
    if kind == "up":
        def f():
            return word.upper()
        return f
    def f():
        return word + "!"
    return f

print(make("up", "hi")(), make("bang", "hi")())
