-- Finnhub keys: company earnings for the event calendar.
ALTER TABLE provider_credentials DROP CONSTRAINT provider_credentials_provider_check;
ALTER TABLE provider_credentials ADD CONSTRAINT provider_credentials_provider_check
    CHECK (provider IN ('ALPACA', 'BINANCE', 'COINBASE', 'FINNHUB'));
