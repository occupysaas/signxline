#!/bin/sh
# Make the test authority in the run's private folder. Only the timestamp
# signer and its serial number go into the service.
set -eu
cd "$1"
mkdir tsa
# Keep the host's certificate extensions out of both requests.
cat > request.cnf <<'END'
[req]
distinguished_name = name
[name]
END
openssl req -config request.cnf -new -x509 -newkey rsa:2048 -nodes -days 2 -subj '/CN=Test timestamp root' \
  -addext subjectKeyIdentifier=hash -addext basicConstraints=critical,CA:TRUE -addext keyUsage=critical,keyCertSign,cRLSign \
  -keyout root.key -out server/tsa.pem
openssl req -config request.cnf -new -newkey rsa:2048 -nodes -subj '/CN=Test timestamp signer' \
  -keyout tsa/key -out request
cat > authority.cnf <<'END'
[ca]
default_ca = root
[root]
database = index
certificate = server/tsa.pem
private_key = root.key
default_md = sha256
default_crl_days = 1
crlnumber = number
crl_extensions = list
[list]
authorityKeyIdentifier = keyid
[signer]
basicConstraints = critical,CA:FALSE
keyUsage = critical,digitalSignature
extendedKeyUsage = critical,timeStamping
authorityKeyIdentifier = keyid
subjectKeyIdentifier = hash
END
openssl x509 -req -in request -CA server/tsa.pem -CAkey root.key -set_serial 2 -days 1 \
  -extfile authority.cnf -extensions signer -out tsa/signer.pem
touch index
echo 01 > number
openssl ca -config authority.cnf -gencrl -out list.pem
openssl crl -in list.pem -outform DER -out tsa.crl
rm root.key
cat > tsa/config <<'END'
[tsa]
default_tsa = test
[test]
serial = /tmp/serial
signer_cert = signer.pem
signer_key = key
signer_digest = sha256
default_policy = 1.3.6.1.4.1.55555.1
digests = sha256
ess_cert_id_alg = sha256
END
chmod 755 tsa
chmod 644 tsa/key server/tsa.pem
