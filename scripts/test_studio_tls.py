"""Loopback RTMPS with ephemeral trust, requiring Python cryptography and FFmpeg."""
from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization as serial
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.x509.oid import ExtendedKeyUsageOID, NameOID
from datetime import datetime, timedelta, timezone
from pathlib import Path
import os
import socket
import ssl
import subprocess
import sys
import tempfile
import threading
import time

from test_studio_live import FLAGS, inspect, receiver, terminate


def identities(folder):
    # All keys are test-only, generated afresh and removed with this private directory.
    def name(host):
        return x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, host)])

    def build(host, issuer, key):
        now = datetime.now(timezone.utc)
        return (x509.CertificateBuilder().subject_name(name(host)).issuer_name(name(issuer))
                .serial_number(x509.random_serial_number()).public_key(key.public_key())
                .not_valid_before(now - timedelta(minutes=10))
                .not_valid_after(now + timedelta(hours=2)))

    root_id = "Silune ephemeral QA"
    root = ec.generate_private_key(ec.SECP256R1())
    ca = (build(root_id, root_id, root)
          .add_extension(x509.BasicConstraints(ca=True, path_length=0), critical=True)
          .sign(root, hashes.SHA256()))
    (folder / "test.der").write_bytes(ca.public_bytes(serial.Encoding.DER))

    def issue(host):
        leaf = ec.generate_private_key(ec.SECP256R1())
        cert = (build(host, root_id, leaf)
                .add_extension(x509.BasicConstraints(ca=False, path_length=None), critical=True)
                .add_extension(x509.SubjectAlternativeName([x509.DNSName(host)]), critical=False)
                .add_extension(x509.ExtendedKeyUsage([ExtendedKeyUsageOID.SERVER_AUTH]), critical=False)
                .sign(root, hashes.SHA256()))
        path = folder / f"{host}.pem"
        path.write_bytes(cert.public_bytes(serial.Encoding.PEM)
                         + leaf.private_bytes(serial.Encoding.PEM, serial.PrivateFormat.PKCS8,
                                              serial.NoEncryption()))
        ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        ctx.load_cert_chain(str(path))
        return ctx
    return issue("localhost"), issue("other.invalid")


def forward(source, dest):
    try:
        while data := source.recv(65536):
            dest.sendall(data)
    except (ssl.SSLEOFError, ssl.SSLZeroReturnError, ConnectionResetError, ConnectionAbortedError, BrokenPipeError):
        pass


def run(root, test_binary):
    valid, wrong_host = identities(root)
    with socket.socket() as dest:
        dest.bind(("127.0.0.1", 0))
        port = dest.getsockname()[1]
    movie = root / "rtmps.flv"
    writer = test = None
    with socket.socket() as tls:
        tls.bind(("127.0.0.1", 0))
        tls.listen()
        tls.settimeout(20)
        env = dict(os.environ, SILUNE_TLS_CERT=str(root / "test.der"),
                   SILUNE_TLS_PORT=str(tls.getsockname()[1]))
        try:
            test = subprocess.Popen([str(test_binary), "--ignored", "--exact",
                                     "live::rtmp::tests::isolated_rtmps", "--nocapture"],
                                    env=env, creationflags=FLAGS)
            for ctx in (valid, wrong_host):
                raw, _ = tls.accept()
                with raw:
                    raw.settimeout(5)
                    try:
                        with ctx.wrap_socket(raw, server_side=True) as peer:
                            assert not peer.recv(1), "Received RTMP data before certificate acceptance"
                    except (ssl.SSLError, ConnectionResetError, ConnectionAbortedError):
                        pass
            print("PASS unknown issuer and hostname mismatch rejected before RTMP")
            writer = receiver(movie, "rtmp", port, False, None)
            raw, _ = tls.accept()
            with raw, valid.wrap_socket(raw, server_side=True) as peer:
                time.sleep(0.25)
                print("TLS", peer.version())
                with socket.create_connection(("127.0.0.1", port), timeout=10) as sink:
                    returning = threading.Thread(target=forward, args=(sink, peer), daemon=True)
                    returning.start()
                    forward(peer, sink)
                    sink.shutdown(socket.SHUT_WR)
                    returning.join(timeout=3)
            assert test.wait(timeout=15) == 0
            writer.wait(timeout=15)
            assert inspect(movie, False) == (0, 89)
        finally:
            terminate(writer)
            terminate(test)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="silune-rtmps-") as directory:
        run(Path(directory), Path(sys.argv[1]).resolve(strict=True))
