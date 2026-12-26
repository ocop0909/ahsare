FROM python:3.9-slim-bookworm@sha256:a02e9c5406c416c504d6c9a1a306ff4080c3173f1008d192f953bd20382a2d5c
RUN pip install --no-cache-dir --only-binary=:all: pytest==7.4.4 mpmath==1.3.0 numpy==1.24.4
COPY probe.py /probe.py
WORKDIR /work
ENTRYPOINT ["python","-B","/probe.py"]
