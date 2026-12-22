from urllib.parse import urlparse, parse_qs, quote, urlencode
u = urlparse("https://a.com:80/p/q?x=1&y=2#f")
print(u.netloc, u.path, parse_qs(u.query), quote("a b/c"), urlencode({"a": 1, "b": "x y"}))
