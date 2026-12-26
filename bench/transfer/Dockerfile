FROM python:3.12.10-slim-bookworm
RUN pip install --only-binary=:all: --no-cache-dir pytest==8.4.1 hypothesis==6.135.9 nose2==0.15.1 wcwidth==0.2.13 setuptools==75.8.2
RUN printf '#!/usr/local/bin/python\nfrom ftfy.cli import main\nraise SystemExit(main())\n' > /usr/local/bin/ftfy && chmod +x /usr/local/bin/ftfy
COPY probes.py check.sh /
WORKDIR /tmp
ENV PYTHONDONTWRITEBYTECODE=1 PYTHONHASHSEED=0 PYTHONPATH=/tmp/src HOME=/tmp LANG=C.UTF-8 TZ=UTC
USER 65534:65534
ENTRYPOINT ["/bin/sh","/check.sh"]
