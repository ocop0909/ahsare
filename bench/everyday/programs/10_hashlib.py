import hashlib, base64
print(hashlib.sha256(b"abc").hexdigest())
print(hashlib.md5("x".encode()).hexdigest())
print(base64.b64encode(b"hello").decode())
