FROM python:3.12.10-slim-bookworm
RUN pip install --no-cache-dir --only-binary=:all: pytest==8.4.1 pytest-lazy-fixtures==1.1.4 pytest-mock==3.14.1 setuptools==75.8.2 typing-extensions==4.15.0 markdown-it-py==3.0.0 pygments==2.19.2 attrs==25.3.0 six==1.17.0 hypothesis==6.135.9 sortedcontainers==2.4.0
RUN pip install --no-cache-dir whatever==0.7
COPY wild/probe.py wild/witness.py /
WORKDIR /tmp
ENV PYTHONDONTWRITEBYTECODE=1 PYTHONHASHSEED=0 PYTEST_DISABLE_PLUGIN_AUTOLOAD=1 HOME=/tmp LANG=C.UTF-8 TZ=UTC PYTHONPATH=/tmp/tree/docs/advanced
USER 65534:65534
ENTRYPOINT ["python","-B","/probe.py"]
# PyDash keeps reveal_type samples in a separate mypy-only suite.
ENV PYTEST_ADDOPTS=--ignore=tests/pytest_mypy_testing
COPY hundred/observe.py hundred/edges.py /
COPY learn/conditions.py /
