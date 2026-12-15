for t in [-3.26, 18.44, 41.06]:
    band = "cold" if t < 0 else "mild" if 0 <= t < 30 else "hot"
    print(f"{round(t, 1)}: {band}, about {round(t)}")
