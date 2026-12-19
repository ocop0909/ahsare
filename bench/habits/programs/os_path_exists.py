import os
with open("here.txt", "w") as f:
    f.write("x")
print(os.path.exists("here.txt"), os.path.exists("nowhere.txt"))
