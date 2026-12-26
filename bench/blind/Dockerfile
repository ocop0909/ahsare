FROM python:3.12.10-slim-bookworm
RUN pip install --no-cache-dir --only-binary=:all: pytest==8.3.5 numpy==1.26.4 scipy==1.13.1 packaging==24.2 \
 && mkdir -p /opt/metadata/networkx-0.dist-info \
 && printf '[networkx.backends]\nnx_loopback = networkx.classes.tests.dispatch_interface:backend_interface\n' >/opt/metadata/networkx-0.dist-info/entry_points.txt \
 && printf 'Name: networkx\nVersion: 0\n' >/opt/metadata/networkx-0.dist-info/METADATA
COPY probe.py /probe.py
WORKDIR /tmp
ENV PYTHONPATH=/opt/metadata PYTHONDONTWRITEBYTECODE=1 OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1 PYTHONHASHSEED=0 PYTEST_DISABLE_PLUGIN_AUTOLOAD=1 HOME=/tmp
ENTRYPOINT ["python","-B","/probe.py"]
