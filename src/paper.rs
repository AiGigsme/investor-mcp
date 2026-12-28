//! Local paper-trading ledger. Simulated fills only; no real orders are placed.

use crate::robinhood::{normalize_symbol, Quote};
use crate::util::{clean, now_iso, round_to};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Write;
use std::path::Path;

pub const DEFAULT_INITIAL_CASH: f64 = 100_000.0;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Position {
    pub symbol: String,
    pub quantity: f64,
    pub avg_cost: f64,
    pub opened_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Trade {
    pub id: String,
    pub ts: String,
    pub side: String,
    pub symbol: String,
    pub quantity: f64,
    pub price: f64,
    pub notional: f64,
    #[serde(default)]
    pub realized_pnl: Option<f64>,
    #[serde(default)]
    pub note: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PaperState {
    pub version: u32,
    pub initial_cash: f64,
    pub cash: f64,
    pub positions: BTreeMap<String, Position>,
    #[serde(default)]
    pub trades: Vec<Trade>,
    pub created_at: String,
    pub updated_at: String,
}

fn validate_cash(initial_cash: f64) -> Result<(), String> {
    if !(initial_cash.is_finite() && (100.0..=1_000_000_000.0).contains(&initial_cash)) {
        return Err("initial_cash must be between 100 and 1,000,000,000".into());
    }
    Ok(())
}

fn validate_price(price: f64) -> Result<(), String> {
    if !(price.is_finite() && price > 0.0) {
        return Err("fill price must be a positive number".into());
    }
    Ok(())
}

impl PaperState {
    pub fn new(initial_cash: f64) -> Result<Self, String> {
        validate_cash(initial_cash)?;
        let ts = now_iso();
        Ok(PaperState {
            version: 1,
            initial_cash: clean(initial_cash),
            cash: clean(initial_cash),
            positions: BTreeMap::new(),
            trades: Vec::new(),
            created_at: ts.clone(),
            updated_at: ts,
        })
    }

    pub fn load(home: &Path) -> Result<Self, String> {
        let path = home.join("paper.json");
        if !path.exists() {
            return Self::new(DEFAULT_INITIAL_CASH);
        }
        let text = fs::read_to_string(&path).map_err(|e| {
            format!(
                "could not read paper state at {}: {e}. Run paper_reset to start a fresh paper account.",
                path.display()
            )
        })?;
        let state: PaperState = serde_json::from_str(&text).map_err(|e| {
            format!(
                "paper state at {} is corrupt ({e}). Run paper_reset to start a fresh paper account.",
                path.display()
            )
        })?;
        if state.version != 1 || !state.cash.is_finite() || !state.initial_cash.is_finite() {
            return Err(
                "paper state has an unsupported version or invalid cash value; run paper_reset"
                    .into(),
            );
        }
        Ok(state)
    }

    pub fn save(&self, home: &Path) -> Result<(), String> {
        fs::create_dir_all(home)
            .map_err(|e| format!("could not create state directory {}: {e}", home.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(home, fs::Permissions::from_mode(0o700));
        }
        let path = home.join("paper.json");
        let tmp = home.join(format!(".paper.json.tmp-{}", std::process::id()));
        let body = serde_json::to_string_pretty(self)
            .map_err(|e| format!("could not serialize paper state: {e}"))?;
        let result = (|| -> Result<(), String> {
            let mut f = fs::File::create(&tmp)
                .map_err(|e| format!("could not create {}: {e}", tmp.display()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = f.set_permissions(fs::Permissions::from_mode(0o600));
            }
            f.write_all(body.as_bytes())
                .map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
            f.sync_all().ok();
            drop(f);
            fs::rename(&tmp, &path)
                .map_err(|e| format!("could not replace {}: {e}", path.display()))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&tmp);
        }
        result
    }

    fn next_trade_id(&self) -> String {
        format!("t{}", self.trades.len() + 1)
    }

    /// Simulated buy. Provide exactly one of `quantity` or `notional`.
    pub fn execute_buy(
        &mut self,
        symbol: &str,
        quantity: Option<f64>,
        notional: Option<f64>,
        fill_price: f64,
        note: Option<String>,
        ts: String,
    ) -> Result<Value, String> {
        validate_price(fill_price)?;
        let sym = normalize_symbol(symbol)?;
        if quantity.is_some() && notional.is_some() {
            return Err("provide either quantity or notional, not both".into());
        }
        let qty = match (quantity, notional) {
            (Some(q), None) => {
                if !(q.is_finite() && q > 0.0) {
                    return Err("quantity must be a positive number".into());
                }
                q
            }
            (None, Some(amount)) => {
                if !(amount.is_finite() && amount > 0.0) {
                    return Err("notional must be a positive number".into());
                }
                amount / fill_price
            }
            _ => return Err("provide either quantity or notional".into()),
        };
        let cost = qty * fill_price;
        if cost > self.cash + 1e-6 {
            return Err(format!(
                "insufficient paper cash: order costs ${:.2} but only ${:.2} is available",
                cost, self.cash
            ));
        }
        self.cash = clean((self.cash - cost).max(0.0));
        let (new_qty, new_avg) = {
            let pos = self.positions.entry(sym.clone()).or_insert(Position {
                symbol: sym.clone(),
                quantity: 0.0,
                avg_cost: 0.0,
                opened_at: ts.clone(),
            });
            let old_qty = pos.quantity;
            let new_qty = old_qty + qty;
            pos.avg_cost = clean((old_qty * pos.avg_cost + cost) / new_qty);
            pos.quantity = clean(new_qty);
            (pos.quantity, pos.avg_cost)
        };
        let id = self.next_trade_id();
        self.trades.push(Trade {
            id: id.clone(),
            ts: ts.clone(),
            side: "BUY".into(),
            symbol: sym.clone(),
            quantity: clean(qty),
            price: clean(fill_price),
            notional: clean(cost),
            realized_pnl: None,
            note: note.clone(),
        });
        self.updated_at = ts.clone();
        Ok(json!({
            "action": "BUY",
            "status": "filled_simulated",
            "trade_id": id,
            "ts": ts,
            "symbol": sym,
            "quantity": round_to(qty, 6),
            "fill_price": round_to(fill_price, 4),
            "notional": round_to(cost, 2),
            "cash_after": round_to(self.cash, 2),
            "position": {
                "quantity": round_to(new_qty, 6),
                "avg_cost": round_to(new_avg, 4),
            },
            "note": note,
            "disclaimer": "Simulated paper fill; no real order was placed.",
        }))
    }

    /// Simulated sell. `quantity = None` sells the whole position.
    pub fn execute_sell(
        &mut self,
        symbol: &str,
        quantity: Option<f64>,
        fill_price: f64,
        note: Option<String>,
        ts: String,
    ) -> Result<Value, String> {
        validate_price(fill_price)?;
        let sym = normalize_symbol(symbol)?;
        let Some(pos) = self.positions.get(&sym).cloned() else {
            return Err(format!("no paper position in {sym} to sell"));
        };
        let qty = match quantity {
            Some(q) => {
                if !(q.is_finite() && q > 0.0) {
                    return Err("quantity must be a positive number".into());
                }
                if q > pos.quantity + 1e-6 {
                    return Err(format!(
                        "cannot sell {} shares of {}: only {} held (shorting is not supported)",
                        round_to(q, 6),
                        sym,
                        round_to(pos.quantity, 6)
                    ));
                }
                q.min(pos.quantity)
            }
            None => pos.quantity,
        };
        let proceeds = qty * fill_price;
        let realized = (fill_price - pos.avg_cost) * qty;
        self.cash = clean(self.cash + proceeds);
        let remaining = (pos.quantity - qty).max(0.0);
        if remaining <= 1e-7 {
            self.positions.remove(&sym);
        } else if let Some(p) = self.positions.get_mut(&sym) {
            p.quantity = clean(remaining);
        }
        let id = self.next_trade_id();
        self.trades.push(Trade {
            id: id.clone(),
            ts: ts.clone(),
            side: "SELL".into(),
            symbol: sym.clone(),
            quantity: clean(qty),
            price: clean(fill_price),
            notional: clean(proceeds),
            realized_pnl: Some(clean(realized)),
            note: note.clone(),
        });
        self.updated_at = ts.clone();
        Ok(json!({
            "action": "SELL",
            "status": "filled_simulated",
            "trade_id": id,
            "ts": ts,
            "symbol": sym,
            "quantity": round_to(qty, 6),
            "fill_price": round_to(fill_price, 4),
            "proceeds": round_to(proceeds, 2),
            "realized_pnl": round_to(realized, 2),
            "cash_after": round_to(self.cash, 2),
            "remaining_quantity": round_to(remaining, 6),
            "note": note,
            "disclaimer": "Simulated paper fill; no real order was placed.",
        }))
    }

    pub fn realized_pnl_total(&self) -> f64 {
        self.trades
            .iter()
            .filter_map(|t| t.realized_pnl)
            .sum::<f64>()
    }

    /// Mark positions to live quotes (falling back to cost basis with a warning).
    pub fn portfolio(
        &self,
        quotes: &HashMap<String, Quote>,
        quote_errors: &HashMap<String, String>,
        as_of: &str,
    ) -> Value {
        struct Row {
            position: Position,
            mark: f64,
            market_value: f64,
            unrealized: f64,
            price_source: &'static str,
        }
        let mut rows: Vec<Row> = Vec::new();
        let mut warnings: Vec<String> = Vec::new();
        for pos in self.positions.values() {
            let (mark, source) = match quotes.get(&pos.symbol) {
                Some(q) if q.price > 0.0 => (q.price, "robinhood_live"),
                _ => (pos.avg_cost, "cost_basis_fallback"),
            };
            if source == "cost_basis_fallback" {
                let why = quote_errors
                    .get(&pos.symbol)
                    .cloned()
                    .unwrap_or_else(|| "no live quote returned".into());
                warnings.push(format!(
                    "{}: live quote unavailable ({}); valued at cost basis.",
                    pos.symbol, why
                ));
            }
            let market_value = pos.quantity * mark;
            let unrealized = (mark - pos.avg_cost) * pos.quantity;
            rows.push(Row {
                position: pos.clone(),
                mark,
                market_value,
                unrealized,
                price_source: source,
            });
        }
        let total_market_value: f64 = rows.iter().map(|r| r.market_value).sum();
        let total_equity = self.cash + total_market_value;
        let total_unrealized: f64 = rows.iter().map(|r| r.unrealized).sum();
        let total_realized = self.realized_pnl_total();
        let total_return_pct = if self.initial_cash > 0.0 {
            (total_equity / self.initial_cash - 1.0) * 100.0
        } else {
            0.0
        };
        let positions: Vec<Value> = rows
            .iter()
            .map(|r| {
                let pct = if r.position.avg_cost > 0.0 {
                    (r.mark / r.position.avg_cost - 1.0) * 100.0
                } else {
                    0.0
                };
                let weight = if total_equity > 0.0 {
                    r.market_value / total_equity * 100.0
                } else {
                    0.0
                };
                let quote = quotes.get(&r.position.symbol);
                json!({
                    "symbol": r.position.symbol,
                    "quantity": round_to(r.position.quantity, 6),
                    "avg_cost": round_to(r.position.avg_cost, 4),
                    "last_price": round_to(r.mark, 4),
                    "bid": quote.map(|q| round_to(q.bid, 4)),
                    "ask": quote.map(|q| round_to(q.ask, 4)),
                    "price_source": r.price_source,
                    "market_value": round_to(r.market_value, 2),
                    "unrealized_pnl": round_to(r.unrealized, 2),
                    "unrealized_pnl_pct": round_to(pct, 2),
                    "weight_pct": round_to(weight, 2),
                    "opened_at": r.position.opened_at,
                })
            })
            .collect();
        let cash_pct = if total_equity > 0.0 {
            self.cash / total_equity * 100.0
        } else {
            0.0
        };
        let mut out = json!({
            "as_of": as_of,
            "account_type": "simulated paper portfolio (no real orders)",
            "initial_cash": round_to(self.initial_cash, 2),
            "cash": round_to(self.cash, 2),
            "positions_count": positions.len(),
            "positions": positions,
            "total_market_value": round_to(total_market_value, 2),
            "total_equity": round_to(total_equity, 2),
            "total_unrealized_pnl": round_to(total_unrealized, 2),
            "total_realized_pnl": round_to(total_realized, 2),
            "total_return_pct": round_to(total_return_pct, 2),
            "allocation": {
                "cash_pct": round_to(cash_pct, 2),
                "positions_pct": round_to(100.0 - cash_pct, 2),
            },
            "trades_recorded": self.trades.len(),
            "created_at": self.created_at,
            "updated_at": self.updated_at,
            "note": "Paper trading only. Fills use the live Robinhood quote (ask for buys, bid for sells when present) with no commission or slippage model.",
        });
        if !warnings.is_empty() {
            out["warnings"] = json!(warnings);
        }
        out
    }

    pub fn history(&self, limit: usize) -> Value {
        let total = self.trades.len();
        let mut items: Vec<Value> = self
            .trades
            .iter()
            .rev()
            .take(limit)
            .map(|t| {
                json!({
                    "id": t.id,
                    "ts": t.ts,
                    "side": t.side,
                    "symbol": t.symbol,
                    "quantity": round_to(t.quantity, 6),
                    "price": round_to(t.price, 4),
                    "notional": round_to(t.notional, 2),
                    "realized_pnl": t.realized_pnl.map(|x| round_to(x, 2)),
                    "note": t.note,
                })
            })
            .collect();
        let sells: Vec<&Trade> = self
            .trades
            .iter()
            .filter(|t| t.side == "SELL" && t.realized_pnl.is_some())
            .collect();
        let wins = sells
            .iter()
            .filter(|t| t.realized_pnl.unwrap_or(0.0) > 0.0)
            .count();
        let stats = json!({
            "total_trades": total,
            "closed_trades": sells.len(),
            "win_rate_pct": if sells.is_empty() { Value::Null } else { json!(round_to(wins as f64 / sells.len() as f64 * 100.0, 1)) },
            "realized_pnl_total": round_to(self.realized_pnl_total(), 2),
        });
        items.shrink_to_fit();
        json!({
            "returned": items.len(),
            "total_trades": total,
            "order": "newest first",
            "stats": stats,
            "trades": items,
            "note": "Simulated paper trades only.",
        })
    }
}

/// Reset the paper account in memory (caller saves it).
pub fn reset_state(initial_cash: f64) -> Result<PaperState, String> {
    PaperState::new(initial_cash)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn q(symbol: &str, price: f64) -> Quote {
        Quote {
            symbol: symbol.into(),
            price,
            bid: price - 0.01,
            ask: price + 0.01,
            previous_close: price,
            extended_hours_price: None,
            updated_at: "2026-12-26T00:00:00Z".into(),
            venue_trade_time: None,
            trading_halted: false,
            has_traded: true,
        }
    }

    #[test]
    fn buy_sell_accounting_and_realized_pnl() {
        let mut s = PaperState::new(10_000.0).unwrap();
        let b = s
            .execute_buy(
                "aapl",
                Some(10.0),
                None,
                100.0,
                Some("test".into()),
                "t1".into(),
            )
            .unwrap();
        assert_eq!(b["quantity"], 10.0);
        assert_eq!(b["cash_after"], 9000.0);
        assert_eq!(s.positions["AAPL"].avg_cost, 100.0);

        // Add at a higher price: average cost updates.
        s.execute_buy("AAPL", None, Some(2000.0), 200.0, None, "t2".into())
            .unwrap();
        assert_eq!(s.positions["AAPL"].quantity, 20.0);
        assert_eq!(s.positions["AAPL"].avg_cost, 150.0);

        // Sell half at 180 -> realized +300 on 10 shares.
        let sell = s
            .execute_sell("AAPL", Some(10.0), 180.0, None, "t3".into())
            .unwrap();
        assert_eq!(sell["realized_pnl"], 300.0);
        assert_eq!(sell["remaining_quantity"], 10.0);
        assert_eq!(s.cash, 9000.0 - 2000.0 + 1800.0);

        // Sell the rest (None = all).
        let sell2 = s
            .execute_sell("AAPL", None, 160.0, None, "t4".into())
            .unwrap();
        assert_eq!(sell2["realized_pnl"], 100.0);
        assert!(s.positions.is_empty());
        assert_eq!(s.realized_pnl_total(), 400.0);
        assert_eq!(s.trades.len(), 4);
    }

    #[test]
    fn rejects_bad_orders() {
        let mut s = PaperState::new(1000.0).unwrap();
        assert!(s
            .execute_buy("AAPL", Some(11.0), None, 100.0, None, "t".into())
            .is_err());
        assert!(s
            .execute_buy("AAPL", Some(1.0), Some(100.0), 100.0, None, "t".into())
            .is_err());
        assert!(s
            .execute_sell("AAPL", Some(1.0), 100.0, None, "t".into())
            .is_err());
        s.execute_buy("AAPL", Some(5.0), None, 100.0, None, "t".into())
            .unwrap();
        assert!(s
            .execute_sell("AAPL", Some(6.0), 100.0, None, "t".into())
            .is_err());
        assert!(s
            .execute_buy("AAPL", Some(-1.0), None, 100.0, None, "t".into())
            .is_err());
        assert!(PaperState::new(50.0).is_err());
    }

    #[test]
    fn portfolio_marks_live_and_falls_back_to_cost() {
        let mut s = PaperState::new(10_000.0).unwrap();
        s.execute_buy("AAPL", Some(10.0), None, 100.0, None, "t1".into())
            .unwrap();
        s.execute_buy("MSFT", Some(5.0), None, 200.0, None, "t2".into())
            .unwrap();
        let mut quotes = HashMap::new();
        quotes.insert("AAPL".to_string(), q("AAPL", 110.0));
        let mut errors = HashMap::new();
        errors.insert("MSFT".to_string(), "HTTP 500".to_string());
        let p = s.portfolio(&quotes, &errors, "2026-12-26T00:00:00Z");
        assert_eq!(p["cash"], 8000.0);
        assert_eq!(p["total_market_value"], 2100.0); // 1100 + 1000 fallback
        assert_eq!(p["total_equity"], 10100.0);
        assert_eq!(p["total_unrealized_pnl"], 100.0);
        assert_eq!(p["positions"][1]["price_source"], "cost_basis_fallback");
        assert!(p["warnings"].as_array().unwrap().len() == 1);
    }

    #[test]
    fn state_roundtrip_and_corruption_handling() {
        let dir = tempdir().unwrap();
        let mut s = PaperState::new(5000.0).unwrap();
        s.execute_buy("SPY", Some(1.0), None, 500.0, None, "t1".into())
            .unwrap();
        s.save(dir.path()).unwrap();
        let loaded = PaperState::load(dir.path()).unwrap();
        assert_eq!(loaded.cash, 4500.0);
        assert_eq!(loaded.positions["SPY"].quantity, 1.0);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dir.path().join("paper.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        fs::write(dir.path().join("paper.json"), "{not json").unwrap();
        assert!(PaperState::load(dir.path()).is_err());
        fs::remove_file(dir.path().join("paper.json")).unwrap();
        assert_eq!(
            PaperState::load(dir.path()).unwrap().initial_cash,
            DEFAULT_INITIAL_CASH
        );
    }

    #[test]
    fn history_is_newest_first() {
        let mut s = PaperState::new(5000.0).unwrap();
        s.execute_buy("SPY", Some(1.0), None, 500.0, None, "t1".into())
            .unwrap();
        let h = s.history(10);
        assert_eq!(h["returned"], 1);
        assert_eq!(h["trades"][0]["id"], "t1");
    }
}
