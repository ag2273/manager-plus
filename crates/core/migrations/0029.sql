        -- Import shipments on goods receipts (#118): a shipment's costs can spread over what
        -- receipts brought in, as well as over direct purchase invoices.
        CREATE TABLE import_shipment_receipts (
          shipment_id INTEGER NOT NULL REFERENCES import_shipments (id),
          receipt_id INTEGER NOT NULL UNIQUE REFERENCES goods_receipts (id)
        ) STRICT;
        CREATE TABLE import_shipment_receipt_lines (
          id INTEGER PRIMARY KEY,
          shipment_id INTEGER NOT NULL REFERENCES import_shipments (id),
          receipt_line_id INTEGER NOT NULL REFERENCES goods_receipt_lines (id),
          quantity INTEGER NOT NULL,
          goods INTEGER NOT NULL,
          allocated INTEGER NOT NULL,
          to_stock INTEGER NOT NULL,
          to_cost_of_sales INTEGER NOT NULL
        ) STRICT;
        CREATE INDEX import_shipment_receipt_lines_shipment ON import_shipment_receipt_lines (shipment_id);
