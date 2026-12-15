queue = ["a", "b", "c", "d"]
queue.remove("c")
queue.insert(1, "x")
while queue:
    job = queue.pop(0)
    print(f"run {job}, {len(queue)} left")
