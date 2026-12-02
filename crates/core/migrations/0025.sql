        -- Purchase orders (#115): goods asked of a supplier, posting nothing. Lines keep the base
        -- quantity, for what is still to come in, and the price and VAT worked out on the order's date.
        CREATE TABLE purchase_orders (
          id INTEGER PRIMARY KEY,
          number INTEGER NOT NULL UNIQUE,
          date TEXT NOT NULL,
          supplier_id INTEGER NOT NULL REFERENCES suppliers (id),
          warehouse_id INTEGER NOT NULL REFERENCES warehouses (id),
          reference TEXT NOT NULL,
          notes TEXT NOT NULL,
          currency TEXT NOT NULL,
          rate INTEGER NOT NULL CHECK (rate > 0),
          status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'cancelled')),
          user_id INTEGER NOT NULL REFERENCES users (id)
        ) STRICT;
        CREATE TABLE purchase_order_lines (
          id INTEGER PRIMARY KEY,
          order_id INTEGER NOT NULL REFERENCES purchase_orders (id),
          item_id INTEGER NOT NULL REFERENCES items (id),
          unit TEXT NOT NULL CHECK (unit IN ('base', 'pack')),
          quantity INTEGER NOT NULL CHECK (quantity > 0),
          base_quantity INTEGER NOT NULL CHECK (base_quantity > 0),
          unit_price INTEGER NOT NULL CHECK (unit_price >= 0),
          net INTEGER NOT NULL,
          vat_rate INTEGER NOT NULL,
          vat INTEGER NOT NULL
        ) STRICT;
        CREATE INDEX purchase_order_lines_item ON purchase_order_lines (item_id);
