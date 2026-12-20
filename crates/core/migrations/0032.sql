        -- Sales invoice from delivery notes (#123). Each delivery is invoiced once; each invoice
        -- line records the delivery line it bills, whose stock and cost the delivery already posted.
        CREATE TABLE sales_delivery_invoices (
          delivery_id INTEGER PRIMARY KEY REFERENCES sales_deliveries (id),
          invoice_id INTEGER NOT NULL REFERENCES sales_invoices (id)
        ) STRICT;
        CREATE INDEX sales_delivery_invoices_invoice ON sales_delivery_invoices (invoice_id);
        CREATE TABLE sales_invoice_delivery_lines (
          invoice_line_id INTEGER PRIMARY KEY REFERENCES sales_invoice_lines (id),
          delivery_line_id INTEGER NOT NULL UNIQUE REFERENCES sales_delivery_lines (id)
        ) STRICT;
