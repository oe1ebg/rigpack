// A minimal store with the Svelte store contract (`subscribe` calls back at once and on every change), so that components
// can use `$store` while this module stays plain TypeScript with no Svelte import.
export type Subscriber<T> = (value: T) => void;
export type Unsubscriber = () => void;

export interface Readable<T> {
  subscribe(run: Subscriber<T>): Unsubscriber;
}

export interface Writable<T> extends Readable<T> {
  get(): T;
  set(value: T): void;
  update(fn: (value: T) => T): void;
}

export function writable<T>(initial: T): Writable<T> {
  let value = initial;
  const subscribers = new Set<Subscriber<T>>();
  return {
    get: () => value,
    set(next: T) {
      if (Object.is(next, value)) return;
      value = next;
      for (const run of [...subscribers]) run(value);
    },
    update(fn: (value: T) => T) {
      this.set(fn(value));
    },
    subscribe(run: Subscriber<T>) {
      subscribers.add(run);
      run(value);
      return () => {
        subscribers.delete(run);
      };
    },
  };
}
