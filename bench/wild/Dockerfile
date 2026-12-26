FROM python:3.12.10-slim-bookworm
RUN pip install --no-cache-dir --only-binary=:all: pytest==8.4.1 simplejson==3.20.1 click==8.1.8 PyYAML==6.0.2 Markdown==3.8.2 wcwidth==0.9.6 pytest-lazy-fixtures==1.1.4 pytest-mock==3.14.1 setuptools==75.8.2 hypothesis==6.135.9 six==1.17.0 && rm -rf /usr/local/lib/python3.12/site-packages/markdown
RUN printf '#!/usr/local/bin/python\nfrom dotenv.cli import cli\ncli()\n' > /usr/local/bin/dotenv && chmod +x /usr/local/bin/dotenv
COPY probe.py witness.py /
WORKDIR /tmp
ENV PYTHONDONTWRITEBYTECODE=1 PYTHONHASHSEED=0 PYTEST_DISABLE_PLUGIN_AUTOLOAD=1 HOME=/tmp LANG=C.UTF-8 TZ=UTC
USER 65534:65534
ENTRYPOINT ["python","-B","/probe.py"]
