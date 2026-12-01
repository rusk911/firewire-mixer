type Entry<T> = { value: T; key: string | null };

export class MonitorQueue<T> {
  private queue: Entry<T>[] = [];
  private running = false;
  private execute: (value: T) => Promise<void>;
  private onError: (error: unknown) => void;
  private onIdle: () => void;

  constructor(
    execute: (value: T) => Promise<void>,
    onError: (error: unknown) => void,
    onIdle: () => void,
  ) {
    this.execute = execute;
    this.onError = onError;
    this.onIdle = onIdle;
  }

  get busy(): boolean {
    return this.running || this.queue.length > 0;
  }

  enqueue(value: T, key: string | null = null): void {
    const last = this.queue[this.queue.length - 1];
    if (key !== null && last?.key === key) {
      last.value = value;
    } else {
      this.queue.push({ value, key });
    }
    void this.drain();
  }

  private async drain(): Promise<void> {
    if (this.running) return;
    this.running = true;
    while (this.queue.length) {
      const entry = this.queue.shift();
      if (!entry) break;
      try {
        await this.execute(entry.value);
      } catch (error) {
        this.onError(error);
      }
    }
    this.running = false;
    this.onIdle();
  }
}
