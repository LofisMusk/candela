//! Bars and prices from the server.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use candela_client::{
    BarsRequest, Client, Error, MarketEvent, Realtime, Result, StreamStatus, SymbolInfo,
};
use candela_model::{Symbol, Timeframe, TimestampMs};
use futures_util::future::join;
use gtk::glib;

use crate::chart_view::{ChartView, SharedChart};
use crate::task::{Task, backoff};
use crate::watchlist::Quote;

/// Bars per request.
const PAGE: u32 = 1000;
/// After a page of history failed.
const PAGE_RETRY: Duration = Duration::from_secs(5);

/// The client and what it said about symbols.
#[derive(Clone)]
pub struct Market {
    pub client: Client,
    infos: Rc<RefCell<HashMap<Symbol, SymbolInfo>>>,
}

impl Market {
    pub fn new(client: Client) -> Self {
        Self {
            client,
            infos: Rc::default(),
        }
    }

    /// What is known about `symbol` without asking.
    pub fn known(&self, symbol: &Symbol) -> Option<SymbolInfo> {
        self.infos.borrow().get(symbol).cloned()
    }

    async fn info(&self, symbol: &Symbol) -> Result<SymbolInfo> {
        if let Some(info) = self.known(symbol) {
            return Ok(info);
        }
        let info = self.client.resolve_symbol(symbol.clone()).await?;
        self.infos.borrow_mut().insert(symbol.clone(), info.clone());
        Ok(info)
    }
}

/// How the chart's data is doing.
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Loading,
    Live(Realtime),
    /// The server lost the provider.
    Reconnecting,
    /// What to tell the user.
    Failed(String),
}

struct Parts {
    market: Market,
    chart: SharedChart,
    view: ChartView,
    /// Called before the bars of a symbol are set, since scripts need to know it first.
    describe: Box<dyn Fn(&SymbolInfo)>,
    status: Box<dyn Fn(Status)>,
    paging: RefCell<Option<Task>>,
}

/// Keeps one symbol and timeframe on the chart.
pub struct ChartFeed {
    parts: Rc<Parts>,
    /// What is on the chart, and the task that keeps it there.
    open: RefCell<Option<(Symbol, Timeframe, Task)>>,
}

impl Drop for ChartFeed {
    fn drop(&mut self) {
        // The task holds the parts, and they hold the task.
        self.parts.paging.take();
    }
}

impl ChartFeed {
    pub fn new(
        market: Market,
        chart: SharedChart,
        view: ChartView,
        describe: impl Fn(&SymbolInfo) + 'static,
        status: impl Fn(Status) + 'static,
    ) -> Self {
        Self {
            parts: Rc::new(Parts {
                market,
                chart,
                view,
                describe: Box::new(describe),
                status: Box::new(status),
                paging: RefCell::default(),
            }),
            open: RefCell::default(),
        }
    }

    /// Loads the bars of `symbol` and follows them.
    pub fn open(&self, symbol: Symbol, timeframe: Timeframe) {
        self.parts.paging.take();
        self.parts.chart.borrow_mut().set_bars(Vec::new());
        (self.parts.status)(Status::Loading);
        let task = Task::spawn(self.parts.clone().follow(symbol.clone(), timeframe));
        self.open.replace(Some((symbol, timeframe, task)));
    }

    /// Loads the bars before `before`, the first one on the chart.
    pub fn load_before(&self, before: TimestampMs) {
        let Some((symbol, timeframe, _)) = &*self.open.borrow() else {
            return;
        };
        let request = BarsRequest {
            to: Some(before),
            ..latest(symbol, *timeframe, PAGE)
        };
        let parts = self.parts.clone();
        let task = Task::spawn(async move {
            match parts.market.client.bars(request).await {
                Ok(older) => {
                    // None at all means that this is where the history starts.
                    parts.chart.borrow_mut().prepend_bars(older.bars);
                }
                Err(e) if e.is_transient() => {
                    glib::timeout_future(PAGE_RETRY).await;
                    parts.chart.borrow_mut().history_request_failed();
                }
                // The chart does not ask again before it gets new bars.
                Err(e) => (parts.status)(Status::Failed(e.user_message())),
            }
            parts.view.update();
        });
        self.parts.paging.replace(Some(task));
    }
}

fn latest(symbol: &Symbol, timeframe: Timeframe, limit: u32) -> BarsRequest {
    BarsRequest {
        symbol: symbol.clone(),
        timeframe,
        from: None,
        to: None,
        limit: Some(limit),
    }
}

/// Waits before the next attempt; `false` when another one is of no use.
async fn wait_after(error: &Error, failures: &mut u32) -> bool {
    *failures += 1;
    if error.is_transient() {
        glib::timeout_future(backoff(*failures, error.retry_after_secs())).await;
    }
    error.is_transient()
}

impl Parts {
    async fn follow(self: Rc<Self>, symbol: Symbol, timeframe: Timeframe) {
        // First of all, so that no update is missed: they wait in its queue meanwhile.
        let live = self
            .market
            .client
            .stream()
            .subscribe(symbol.clone(), Some(timeframe));
        let mut realtime = None;
        let mut failures = 0;
        loop {
            let bars = self.market.client.bars(latest(&symbol, timeframe, PAGE));
            let bars = match join(self.market.info(&symbol), bars).await {
                // Without a tick size prices would be shown wrong, so that is worth waiting for.
                (Err(e), _) if e.is_transient() => Err(e),
                (info, Ok(bars)) => {
                    if let Ok(info) = info {
                        (self.describe)(&info);
                    }
                    Ok(bars.bars)
                }
                (_, Err(e)) => Err(e),
            };
            match bars {
                Ok(bars) => self.set_bars(bars),
                Err(e) => {
                    (self.status)(Status::Failed(e.user_message()));
                    if wait_after(&e, &mut failures).await {
                        continue;
                    }
                    return;
                }
            }
            failures = 0;
            // Without an answer from the stream an error of before is over all the same.
            (self.status)(realtime.map_or(Status::Loading, Status::Live));
            loop {
                match live.next().await {
                    None => return,
                    // Updates are missing.
                    Some(MarketEvent::Lagged) => break,
                    Some(MarketEvent::Bar { bar, closed }) => {
                        self.chart.borrow_mut().update_bar(bar, closed);
                        self.view.update();
                    }
                    Some(MarketEvent::Subscribed { realtime: now, .. }) => {
                        realtime = Some(now);
                        (self.status)(Status::Live(now));
                    }
                    Some(MarketEvent::Status { status }) => match (status, realtime) {
                        (StreamStatus::Live, Some(now)) => (self.status)(Status::Live(now)),
                        (StreamStatus::Live, None) => {}
                        _ => (self.status)(Status::Reconnecting),
                    },
                    Some(MarketEvent::Error { message, .. }) => {
                        (self.status)(Status::Failed(message));
                    }
                    Some(_) => {}
                }
            }
        }
    }

    /// Sets the bars, and keeps the place when the user looks at the past.
    fn set_bars(&self, bars: Vec<candela_model::Bar>) {
        self.paging.take();
        let mut chart = self.chart.borrow_mut();
        let place = chart.view_end().filter(|v| !v.live);
        chart.set_bars(bars);
        if let Some(place) = place {
            chart.scroll_to_view_end(place.time);
        }
        drop(chart);
        self.view.update();
    }
}

/// Gets the new price of a symbol.
type Show = Rc<dyn Fn(&Symbol, Quote)>;

/// Keeps the prices of the watchlist up to date.
pub struct Quotes {
    market: Market,
    show: Show,
    tasks: RefCell<HashMap<Symbol, Task>>,
}

impl Quotes {
    pub fn new(market: Market, show: impl Fn(&Symbol, Quote) + 'static) -> Self {
        Self {
            market,
            show: Rc::new(show),
            tasks: RefCell::default(),
        }
    }

    /// Follows exactly these symbols.
    pub fn watch(&self, symbols: &[Symbol]) {
        let mut tasks = self.tasks.borrow_mut();
        tasks.retain(|s, _| symbols.contains(s));
        for symbol in symbols {
            tasks.entry(symbol.clone()).or_insert_with(|| {
                Task::spawn(quote(
                    self.market.clone(),
                    symbol.clone(),
                    self.show.clone(),
                ))
            });
        }
    }
}

/// The change of the day counts from the close of the daily bar before.
async fn quote(market: Market, symbol: Symbol, show: Show) {
    const DAY: Timeframe = Timeframe::Days(1);
    let live = market.client.stream().subscribe(symbol.clone(), Some(DAY));
    let mut failures = 0;
    loop {
        let bars = market.client.bars(latest(&symbol, DAY, 2));
        let (info, bars) = join(market.info(&symbol), bars).await;
        let bars = match bars {
            Ok(bars) => bars.bars,
            Err(e) => {
                if wait_after(&e, &mut failures).await {
                    continue;
                }
                return;
            }
        };
        failures = 0;
        let tick = info.map_or(0.01, |i| i.instrument.tick_size);
        let mut quote = Quote::from_daily(&bars, tick);
        loop {
            if let Some(quote) = quote {
                show(&symbol, quote);
            }
            match live.next().await {
                None => return,
                Some(MarketEvent::Lagged) => break,
                Some(MarketEvent::Bar { bar, .. }) => match &mut quote {
                    Some(quote) => quote.update(&bar),
                    None => quote = Quote::from_daily(&[bar], tick),
                },
                Some(MarketEvent::Trade { tick }) => {
                    if let Some(quote) = &mut quote {
                        quote.last = tick.price;
                    }
                }
                Some(_) => {}
            }
        }
    }
}
