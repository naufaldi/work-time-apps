CREATE TABLE accounts (
  account TEXT PRIMARY KEY,
  epoch INTEGER NOT NULL DEFAULT 0,
  delete_id TEXT,
  deleted_at INTEGER
);

CREATE TABLE uploads (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  account TEXT NOT NULL,
  op_id TEXT NOT NULL,
  kind TEXT NOT NULL,
  id TEXT NOT NULL,
  fields TEXT,
  UNIQUE(account, op_id)
);

CREATE TABLE records (
  account TEXT NOT NULL,
  kind TEXT NOT NULL,
  id TEXT NOT NULL,
  seq INTEGER NOT NULL,
  PRIMARY KEY(account, kind, id)
);

CREATE INDEX changes ON records(account, seq);

CREATE TABLE fields (
  account TEXT NOT NULL,
  kind TEXT NOT NULL,
  id TEXT NOT NULL,
  name TEXT NOT NULL,
  field TEXT NOT NULL,
  seq INTEGER NOT NULL,
  PRIMARY KEY(account, kind, id, name)
);

CREATE TRIGGER merge_upload AFTER INSERT ON uploads BEGIN
  INSERT INTO fields(account, kind, id, name, field, seq)
    SELECT NEW.account, NEW.kind, NEW.id, key, value, NEW.seq
    FROM json_each(NEW.fields) WHERE true
    ON CONFLICT(account, kind, id, name) DO UPDATE SET
      field = CASE WHEN fields.name = 'deleted' THEN
        json_object('v', json(CASE WHEN fields.field ->> 'v' OR excluded.field ->> 'v'
          THEN 'true' ELSE 'false' END),
          'hlc', max(fields.field ->> 'hlc', excluded.field ->> 'hlc'))
        ELSE excluded.field END,
      seq = excluded.seq
    WHERE excluded.field ->> 'hlc' > fields.field ->> 'hlc'
       OR (fields.name = 'deleted' AND excluded.field ->> 'v' AND NOT fields.field ->> 'v');
  INSERT INTO records(account, kind, id, seq)
    SELECT NEW.account, NEW.kind, NEW.id, NEW.seq WHERE changes() > 0
    ON CONFLICT(account, kind, id) DO UPDATE SET seq = excluded.seq;
  UPDATE uploads SET fields = NULL WHERE seq = NEW.seq;
END;

CREATE TRIGGER erase_account AFTER UPDATE OF epoch ON accounts BEGIN
  DELETE FROM fields WHERE account = NEW.account;
  DELETE FROM records WHERE account = NEW.account;
  DELETE FROM uploads WHERE account = NEW.account;
END;
