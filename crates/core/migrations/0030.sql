        -- Sales orders (#121): goods promised to a customer at fixed prices, posting nothing.
        -- An open order reserves its quantity in its warehouse.
        CREATE TABLE sales_orders (
          id INTEGER PRIMARY KEY,
          number INTEGER NOT NULL UNIQUE,
          date TEXT NOT NULL,
          customer_id INTEGER NOT NULL REFERENCES customers (id),
          warehouse_id INTEGER NOT NULL REFERENCES warehouses (id),
          reference TEXT NOT NULL,
          notes TEXT NOT NULL,
          status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'cancelled')),
          user_id INTEGER NOT NULL REFERENCES users (id)
        ) STRICT;
        CREATE TABLE sales_order_lines (
          id INTEGER PRIMARY KEY,
          order_id INTEGER NOT NULL REFERENCES sales_orders (id),
          item_id INTEGER NOT NULL REFERENCES items (id),
          unit TEXT NOT NULL CHECK (unit IN ('base', 'pack')),
          quantity INTEGER NOT NULL CHECK (quantity > 0),
          base_quantity INTEGER NOT NULL CHECK (base_quantity > 0),
          unit_price INTEGER NOT NULL CHECK (unit_price >= 0),
          discount INTEGER NOT NULL CHECK (discount >= 0)
        ) STRICT;
        CREATE INDEX sales_order_lines_order ON sales_order_lines (order_id);
        CREATE INDEX sales_order_lines_item ON sales_order_lines (item_id);
        -- The sales order a quotation became.
        ALTER TABLE quotations ADD COLUMN sales_order_id INTEGER REFERENCES sales_orders (id);
        CREATE UNIQUE INDEX quotations_sales_order ON quotations (sales_order_id);
