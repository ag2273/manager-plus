        -- Delivery notes (#122): goods leaving against a sales order, at average cost. Each line
        -- says which order line it takes from, in that line's unit.
        CREATE TABLE sales_deliveries (
          id INTEGER PRIMARY KEY,
          number INTEGER NOT NULL UNIQUE,
          date TEXT NOT NULL,
          order_id INTEGER NOT NULL REFERENCES sales_orders (id),
          warehouse_id INTEGER NOT NULL REFERENCES warehouses (id),
          notes TEXT NOT NULL,
          entry_id INTEGER REFERENCES journal_entries (id),
          user_id INTEGER NOT NULL REFERENCES users (id)
        ) STRICT;
        CREATE TABLE sales_delivery_lines (
          id INTEGER PRIMARY KEY,
          delivery_id INTEGER NOT NULL REFERENCES sales_deliveries (id),
          order_line_id INTEGER NOT NULL REFERENCES sales_order_lines (id),
          quantity INTEGER NOT NULL CHECK (quantity > 0),
          base_quantity INTEGER NOT NULL CHECK (base_quantity > 0),
          cost INTEGER NOT NULL
        ) STRICT;
        CREATE INDEX sales_delivery_lines_order_line ON sales_delivery_lines (order_line_id);
        CREATE INDEX sales_deliveries_order ON sales_deliveries (order_id);
