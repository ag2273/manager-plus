        -- A supplier's invoice for goods already received (#117). Each receipt is invoiced once;
        -- each invoice line records the receipt line it bills, and where a price difference went.
        CREATE TABLE goods_receipt_invoices (
          receipt_id INTEGER PRIMARY KEY REFERENCES goods_receipts (id),
          purchase_invoice_id INTEGER NOT NULL REFERENCES purchase_invoices (id)
        ) STRICT;
        CREATE INDEX goods_receipt_invoices_invoice ON goods_receipt_invoices (purchase_invoice_id);
        CREATE TABLE purchase_invoice_receipt_lines (
          purchase_line_id INTEGER PRIMARY KEY REFERENCES purchase_invoice_lines (id),
          receipt_line_id INTEGER NOT NULL UNIQUE REFERENCES goods_receipt_lines (id),
          to_stock INTEGER NOT NULL,
          to_cost_of_sales INTEGER NOT NULL
        ) STRICT;
