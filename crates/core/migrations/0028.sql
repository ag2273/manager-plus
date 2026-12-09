        -- Returns to the supplier before invoicing, and voided receipts (#119). A return note takes
        -- part of a receipt's lines back out at the receipt's cost; a voided receipt is undone whole.
        ALTER TABLE goods_receipts ADD COLUMN voided_on TEXT;
        ALTER TABLE goods_receipts ADD COLUMN void_entry_id INTEGER REFERENCES journal_entries (id);
        CREATE TABLE goods_receipt_returns (
          id INTEGER PRIMARY KEY,
          number INTEGER NOT NULL UNIQUE,
          date TEXT NOT NULL,
          receipt_id INTEGER NOT NULL REFERENCES goods_receipts (id),
          reason TEXT NOT NULL,
          entry_id INTEGER REFERENCES journal_entries (id),
          user_id INTEGER NOT NULL REFERENCES users (id)
        ) STRICT;
        CREATE TABLE goods_receipt_return_lines (
          id INTEGER PRIMARY KEY,
          return_id INTEGER NOT NULL REFERENCES goods_receipt_returns (id),
          receipt_line_id INTEGER NOT NULL REFERENCES goods_receipt_lines (id),
          quantity INTEGER NOT NULL CHECK (quantity > 0),
          base_quantity INTEGER NOT NULL CHECK (base_quantity > 0),
          value INTEGER NOT NULL CHECK (value >= 0)
        ) STRICT;
        CREATE INDEX goods_receipt_return_lines_line ON goods_receipt_return_lines (receipt_line_id);
        CREATE INDEX goods_receipt_returns_receipt ON goods_receipt_returns (receipt_id);
        -- What each line of a standing receipt still holds once its returns are taken off.
        CREATE VIEW goods_receipt_kept AS
          SELECT g.id AS line_id, g.receipt_id, g.order_line_id,
                 g.quantity - COALESCE(SUM(x.quantity), 0) AS quantity,
                 g.base_quantity - COALESCE(SUM(x.base_quantity), 0) AS base_quantity,
                 g.value - COALESCE(SUM(x.value), 0) AS value
            FROM goods_receipt_lines g
            JOIN goods_receipts r ON r.id = g.receipt_id AND r.voided_on IS NULL
            LEFT JOIN goods_receipt_return_lines x ON x.receipt_line_id = g.id
           GROUP BY g.id;
