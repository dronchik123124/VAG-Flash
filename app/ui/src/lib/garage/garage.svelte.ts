import {
  commands,
  inTauri,
  IpcError,
  unwrap,
  type CarInput_Deserialize as CarInput,
  type Car_Serialize as Car
} from '#lib/ipc/index.ts';

export type { Car, CarInput };

class GarageState {
  cars = $state<Car[]>([]);
  loaded = $state(false);
  error = $state<IpcError | null>(null);

  async load(): Promise<void> {
    if (!inTauri) {
      this.loaded = true;
      return;
    }
    try {
      this.cars = unwrap(await commands.garageList());
      this.error = null;
    } catch (error) {
      this.error =
        error instanceof IpcError ? error : new IpcError({ code: 'unknown', params: {} });
    } finally {
      this.loaded = true;
    }
  }

  /** Puts a damaged garage file aside and starts empty; returns where it went. */
  async startOver(): Promise<string> {
    const path = unwrap(await commands.garageStartOver());
    await this.load();
    return path;
  }

  async get(id: string): Promise<Car> {
    return unwrap(await commands.garageGet(id));
  }

  async create(input: CarInput): Promise<Car> {
    const car = unwrap(await commands.garageCreate(input));
    this.cars = [...this.cars, car];
    return car;
  }

  async update(id: string, input: CarInput): Promise<Car> {
    const car = unwrap(await commands.garageUpdate(id, input));
    this.cars = this.cars.map((c) => (c.id === id ? car : c));
    return car;
  }

  async remove(id: string): Promise<void> {
    unwrap(await commands.garageDelete(id));
    this.cars = this.cars.filter((c) => c.id !== id);
  }
}

export const garage = new GarageState();
