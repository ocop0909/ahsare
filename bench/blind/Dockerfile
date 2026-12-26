FROM python:3.12.10-slim-bookworm
RUN pip install --no-cache-dir --only-binary=:all: pytest==8.3.5 numpy==1.26.4 scipy==1.13.1 packaging==24.2 pandas==2.2.3 pretend==1.0.9 tomli-w==1.2.0 pyparsing==3.1.4
ARG TRANSFER=0
RUN if [ "$TRANSFER" = "1" ]; then pip install --no-cache-dir --only-binary=:all: pytest==7.4.4 hypothesis==6.125.3 trio==0.28.0 markupsafe==2.1.5 typing-extensions==4.12.2 attrs==25.1.0; fi
COPY probe.py /probe.py
WORKDIR /tmp
ENV PYTHONDONTWRITEBYTECODE=1 OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1 PYTHONHASHSEED=0 PYTEST_DISABLE_PLUGIN_AUTOLOAD=1 HOME=/tmp
ENTRYPOINT ["python","-B","/probe.py"]
ARG HOLDOUT_YEAR=0
RUN if [ "$HOLDOUT_YEAR" = "1" ]; then pip install --only-binary=:all: numpy==2.2.6 scipy==1.15.3 hypothesis==6.135.9 cloudpickle==3.1.1 pympler==1.1 typing-extensions==4.14.0; fi
