        -- Returns before invoicing, and voided delivery notes (#124). A return note takes part of a
        -- delivery's lines back into stock at the delivery's cost; a voided delivery is undone whole.
        ALTER TABLE sales_deliveries ADD COLUMN voided_on TEXT;
        ALTER TABLE sales_deliveries ADD COLUMN void_entry_id INTEGER REFERENCES journal_entries (id);
        CREATE TABLE sales_delivery_returns (
          id INTEGER PRIMARY KEY,
          number INTEGER NOT NULL UNIQUE,
          date TEXT NOT NULL,
          delivery_id INTEGER NOT NULL REFERENCES sales_deliveries (id),
          reason TEXT NOT NULL,
          entry_id INTEGER REFERENCES journal_entries (id),
          user_id INTEGER NOT NULL REFERENCES users (id)
        ) STRICT;
        CREATE TABLE sales_delivery_return_lines (
          id INTEGER PRIMARY KEY,
          return_id INTEGER NOT NULL REFERENCES sales_delivery_returns (id),
          delivery_line_id INTEGER NOT NULL REFERENCES sales_delivery_lines (id),
          quantity INTEGER NOT NULL CHECK (quantity > 0),
          base_quantity INTEGER NOT NULL CHECK (base_quantity > 0),
          cost INTEGER NOT NULL CHECK (cost >= 0)
        ) STRICT;
        CREATE INDEX sales_delivery_return_lines_line ON sales_delivery_return_lines (delivery_line_id);
        CREATE INDEX sales_delivery_returns_delivery ON sales_delivery_returns (delivery_id);
        -- What each line of a standing delivery still holds once its returns are taken off.
        CREATE VIEW sales_delivery_kept AS
          SELECT d.id AS line_id, d.delivery_id, d.order_line_id,
                 d.quantity - COALESCE(SUM(x.quantity), 0) AS quantity,
                 d.base_quantity - COALESCE(SUM(x.base_quantity), 0) AS base_quantity,
                 d.cost - COALESCE(SUM(x.cost), 0) AS cost
            FROM sales_delivery_lines d
            JOIN sales_deliveries n ON n.id = d.delivery_id AND n.voided_on IS NULL
            LEFT JOIN sales_delivery_return_lines x ON x.delivery_line_id = d.id
           GROUP BY d.id;
