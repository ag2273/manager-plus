        -- Goods receipts (#116): goods that arrive against a purchase order, into stock at the
        -- order's price. Each line says which order line it takes from, in that line's unit.
        CREATE TABLE goods_receipts (
          id INTEGER PRIMARY KEY,
          number INTEGER NOT NULL UNIQUE,
          date TEXT NOT NULL,
          order_id INTEGER NOT NULL REFERENCES purchase_orders (id),
          warehouse_id INTEGER NOT NULL REFERENCES warehouses (id),
          reference TEXT NOT NULL,
          notes TEXT NOT NULL,
          rate INTEGER NOT NULL CHECK (rate > 0),
          entry_id INTEGER REFERENCES journal_entries (id),
          user_id INTEGER NOT NULL REFERENCES users (id)
        ) STRICT;
        CREATE TABLE goods_receipt_lines (
          id INTEGER PRIMARY KEY,
          receipt_id INTEGER NOT NULL REFERENCES goods_receipts (id),
          order_line_id INTEGER NOT NULL REFERENCES purchase_order_lines (id),
          quantity INTEGER NOT NULL CHECK (quantity > 0),
          base_quantity INTEGER NOT NULL CHECK (base_quantity > 0),
          value INTEGER NOT NULL CHECK (value >= 0)
        ) STRICT;
        CREATE INDEX goods_receipt_lines_order_line ON goods_receipt_lines (order_line_id);
        CREATE INDEX goods_receipts_order ON goods_receipts (order_id);
