import time
class Retry(Exception):
    pass
def flaky(n=[0]):
    n[0] += 1
    if n[0] < 3:
        raise Retry(f"try {n[0]}")
    return "done"
state = {"n": 0}
def flaky2():
    state["n"] += 1
    if state["n"] < 3:
        raise Retry(f"try {state['n']}")
    return "done"
for attempt in range(5):
    try:
        print(flaky2())
        break
    except Retry as e:
        print("retry", e)
        time.sleep(0.001 * 2 ** attempt)
