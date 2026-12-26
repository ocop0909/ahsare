FROM python:3.12.10-slim-bookworm
RUN pip install --only-binary=:all: --no-cache-dir pytest==9.0.2 freezegun==1.5.5 pytest-benchmark==5.2.3 Babel==2.17.0
ENV PYTHONDONTWRITEBYTECODE=1 HOME=/tmp LANG=C.UTF-8 PYTHONHASHSEED=0
WORKDIR /tmp
COPY check.sh /check.sh
USER 65534:65534
ENTRYPOINT ["/bin/sh", "/check.sh"]
