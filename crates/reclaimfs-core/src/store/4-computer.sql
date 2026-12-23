-- A hash of the computer and user that made the run, for a database that moves between computers.
ALTER TABLE cleanup_run ADD COLUMN computer BLOB;
