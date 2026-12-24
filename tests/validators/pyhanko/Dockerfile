# pyHanko for validate.sh. The versions and hashes are in requirements.txt,
# which comes from requirements.in (see the end of this file).
FROM docker.io/library/python:3.14.9-slim-trixie@sha256:35caba83af2fe6da9a5d922f9b0156f21d1246a48278c58a08bd253303ba42e8
WORKDIR /app
COPY requirements.txt .
RUN pip install --no-cache-dir --no-deps --require-hashes --only-binary :all: \
    --root-user-action ignore -r requirements.txt
COPY check.py .
ENTRYPOINT ["python", "-I", "-W", "ignore", "/app/check.py"]

# To update: change requirements.in, then in this image
#   pip install pip-tools && pip-compile --generate-hashes --strip-extras --no-header requirements.in
