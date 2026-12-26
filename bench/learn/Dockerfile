FROM python:3.12.10-slim-bookworm
RUN pip install --no-cache-dir --only-binary=:all: pytest==8.4.1 pytest-lazy-fixtures==1.1.4 pytest-mock==3.14.1 setuptools==75.8.2 typing-extensions==4.15.0 markdown-it-py==3.0.0 pygments==2.19.2 attrs==25.3.0 six==1.17.0 hypothesis==6.135.9 sortedcontainers==2.4.0
RUN pip install --no-cache-dir whatever==0.7
RUN pip install --no-cache-dir --only-binary=:all: beautifulsoup4==4.13.4 soupsieve==2.7 markupsafe==3.0.2 python-dateutil==2.9.0.post0 pytz==2025.2 tzdata==2025.2 rich==14.0.0 lxml==5.4.0 freezegun==1.5.2 pytest-mock==3.14.1 wcwidth==0.2.13 tomli==2.2.1 cattrs==24.1.3 trio==0.30.0 sortedcontainers==2.4.0 pyyaml==6.0.2 openpyxl==3.1.5 xlrd==2.0.1 xlwt==1.3.0 tabulate==0.9.0
RUN pip install --no-cache-dir odfpy==1.4.1 MarkupPy==1.14 simplejson==3.20.1 typeguard==4.4.4 mock==5.2.0 pytzdata==2020.1 appdirs==1.4.4 coverage==7.8.2 tornado==6.5.1 pytest-benchmark==5.1.0
COPY wild/probe.py wild/witness.py /
WORKDIR /tmp
ENV LEARN_VERSIONS=1 PYTHONDONTWRITEBYTECODE=1 PYTHONHASHSEED=0 PYTEST_DISABLE_PLUGIN_AUTOLOAD=1 HOME=/tmp LANG=C.UTF-8 TZ=UTC PYTHONPATH=/tmp/tree/docs/advanced
USER 65534:65534
ENTRYPOINT ["python","-B","/probe.py"]
COPY hundred/observe.py hundred/edges.py /
COPY learn/conditions.py /
