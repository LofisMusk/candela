import { describe, expect, it, vi } from "vitest";
import {
  watchForUpdates,
  workerToActivate,
  type RegistrationLike,
  type WorkerLike,
} from "./updates";

class FakeWorker extends EventTarget implements WorkerLike {
  state = "installing";
  postMessage = vi.fn();
  set(state: string) {
    this.state = state;
    this.dispatchEvent(new Event("statechange"));
  }
}

class FakeRegistration extends EventTarget implements RegistrationLike {
  waiting: WorkerLike | null = null;
  installing: WorkerLike | null = null;
  found(worker: FakeWorker) {
    this.installing = worker;
    this.dispatchEvent(new Event("updatefound"));
  }
}

describe("watchForUpdates", () => {
  it("reports a version that was already waiting at startup", () => {
    const reg = new FakeRegistration();
    const worker = new FakeWorker();
    worker.state = "installed";
    reg.waiting = worker;
    const onWaiting = vi.fn();
    watchForUpdates(reg, () => true, onWaiting);
    expect(onWaiting).toHaveBeenCalledWith(worker);
  });

  it("reports a new version once it has installed", () => {
    const reg = new FakeRegistration();
    const onWaiting = vi.fn();
    watchForUpdates(reg, () => true, onWaiting);
    const worker = new FakeWorker();
    reg.found(worker);
    expect(onWaiting).not.toHaveBeenCalled();
    worker.set("installed");
    expect(onWaiting).toHaveBeenCalledWith(worker);
  });

  it("does not treat the first install as an update", () => {
    const reg = new FakeRegistration();
    const onWaiting = vi.fn();
    watchForUpdates(reg, () => false, onWaiting);
    const worker = new FakeWorker();
    reg.found(worker);
    worker.set("installed");
    worker.set("activated");
    expect(onWaiting).not.toHaveBeenCalled();
  });

  it("ignores a version that failed to install", () => {
    const reg = new FakeRegistration();
    const onWaiting = vi.fn();
    watchForUpdates(reg, () => true, onWaiting);
    const worker = new FakeWorker();
    reg.found(worker);
    worker.set("redundant");
    expect(onWaiting).not.toHaveBeenCalled();
  });
});

describe("workerToActivate", () => {
  const installed = () => {
    const w = new FakeWorker();
    w.state = "installed";
    return w;
  };

  it("prefers the registration's current waiting worker", () => {
    const stale = new FakeWorker();
    stale.state = "redundant";
    const current = installed();
    const reg = new FakeRegistration();
    reg.waiting = current;
    expect(workerToActivate(reg, stale)).toBe(current);
  });

  it("falls back to the worker we were told about", () => {
    const known = installed();
    expect(workerToActivate(new FakeRegistration(), known)).toBe(known);
    expect(workerToActivate(null, known)).toBe(known);
  });

  it("returns null when nothing can take over", () => {
    const gone = new FakeWorker();
    gone.state = "redundant";
    expect(workerToActivate(new FakeRegistration(), gone)).toBeNull();
    const active = new FakeWorker();
    active.state = "activated";
    expect(workerToActivate(null, active)).toBeNull();
    expect(workerToActivate(null, null)).toBeNull();
  });
});
