# Synthetic profile rows for the disposable Windows upgrade runner.
from pathlib import Path
import sqlite3
import sys


def catalog(profile, mode):
    path = Path(profile) / "clips-v1.sqlite3"
    if mode == "create":
        assert not path.exists()
        with sqlite3.connect(path) as db:
            strict = ' STRICT' if sqlite3.sqlite_version_info >= (3, 37, 0) else ''
            db.executescript(f"""
                PRAGMA user_version=1;
                CREATE TABLE edit_projects_v1(anchor INTEGER PRIMARY KEY, signature BLOB NOT NULL,
                    revision INTEGER NOT NULL, payload BLOB NOT NULL, previous BLOB){strict};
                CREATE TABLE edit_queue_v1(slot INTEGER PRIMARY KEY, owner INTEGER NOT NULL,
                    revision INTEGER NOT NULL, destination TEXT NOT NULL, name TEXT NOT NULL,
                    payload BLOB NOT NULL, attempts INTEGER NOT NULL){strict};
                INSERT INTO edit_projects_v1 VALUES (41,X'55',3,X'7B7D',NULL);
                INSERT INTO edit_queue_v1 VALUES (1,41,3,'','offline.mp4',X'7B7D',2);
            """)
    elif mode in ("restored", "retained"):
        assert path.is_file()
        with sqlite3.connect(path.as_uri() + "?mode=ro", uri=True) as db:
            assert db.execute("PRAGMA quick_check").fetchall() == [("ok",)]
            assert db.execute("SELECT anchor,revision,payload FROM edit_projects_v1").fetchall() == [(41, 3, b"{}")]
            assert db.execute("SELECT owner,revision,attempts FROM edit_queue_v1").fetchall() == [(41, 3, 2)]
    else:
        raise ValueError("Unknown upgrade fixture")
    db.close()


if __name__ == "__main__":
    catalog(sys.argv[1], sys.argv[2])
