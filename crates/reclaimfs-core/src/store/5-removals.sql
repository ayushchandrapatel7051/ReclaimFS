-- What was in an item when its removal for good began, for the case that it does not get to the end.
-- What is left may be removed later, but nothing that somebody has put there since. The row goes once
-- the item is gone.
CREATE TABLE cleanup_contents (
    item_id INTEGER PRIMARY KEY REFERENCES cleanup_item (id),  -- the row that moved it to the trash
    entries BLOB    NOT NULL                                   -- a hash of 8 bytes for each entry
) STRICT;
