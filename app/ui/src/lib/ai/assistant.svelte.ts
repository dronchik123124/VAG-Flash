import { goto } from '$app/navigation';
import { resolve } from '$app/paths';
import { page } from '$app/state';
import { Channel } from '@tauri-apps/api/core';
import { garage } from '#lib/garage/garage.svelte.ts';
import { i18n } from '#lib/i18n.svelte.ts';
import {
  commands,
  inTauri,
  IpcError,
  unwrap,
  type AgentAction_Deserialize as AgentAction,
  type AgentEvent_Deserialize as AgentEvent,
  type AgentFinish,
  type AgentPage,
  type AgentPlace_Serialize as AgentPlace,
  type ToolStatus
} from '#lib/ipc/index.ts';
import { prepare } from '#lib/prepare/prepare.svelte.ts';
import { focus } from './focus.svelte.ts';
import type { EncodedPhoto } from './image.ts';

export type Part =
  | { kind: 'text'; text: string }
  | { kind: 'tool'; id: string; name: string; status: ToolStatus }
  | { kind: 'confirm'; id: string; action: AgentAction; answer: 'open' | 'yes' | 'no' };

export interface Exchange {
  question: string;
  photos: string[];
  /** What the assistant said and did, in order. */
  parts: Part[];
  /** Web pages the answer rests on, in the order it named them. */
  sources: { url: string; title: string }[];
  /** Null while it is still working. */
  finish: AgentFinish | 'stopped' | null;
  error: IpcError | null;
}

function asIpcError(error: unknown): IpcError {
  return error instanceof IpcError ? error : new IpcError({ code: 'unknown', params: {} });
}

const PAGES: Record<string, AgentPage> = {
  '/(app)/start': 'start',
  '/(app)/garage': 'garage',
  '/(app)/garage/new': 'add_car',
  '/(app)/garage/[id]': 'car',
  '/(app)/library': 'library',
  '/(app)/drives': 'drives',
  '/(app)/guides': 'guides',
  '/(app)/settings': 'settings',
  '/(app)/assistant': 'assistant'
};

/** One conversation for the whole app: the page and the side panel show the same one. */
class Assistant {
  exchanges = $state<Exchange[]>([]);
  links = $state<string[]>([]);
  model = $state<string | null>(null);
  /** The side panel next to the current page. */
  panel = $state(false);
  draft = $state('');
  private session: string | null = null;

  get busy(): boolean {
    return this.exchanges.at(-1)?.finish === null;
  }

  /** Something in the conversation waits for the user's click. */
  get asking(): boolean {
    return (
      this.exchanges.at(-1)?.parts.some((p) => p.kind === 'confirm' && p.answer === 'open') === true
    );
  }

  place(): AgentPlace {
    const route = page.route.id ?? '';
    const wizard = route === '/(app)/prepare';
    const onlyCar = garage.cars.length === 1 ? (garage.cars[0]?.id ?? null) : null;
    return {
      page: wizard ? (prepare.job ? 'job' : 'prepare') : (PAGES[route] ?? 'garage'),
      car_id:
        route === '/(app)/garage/[id]' ? (page.params.id ?? null) : (prepare.carId ?? onlyCar),
      job_id: prepare.job?.id ?? null,
      step_key: wizard ? focus.stepKey : null,
      guide_id: route === '/(app)/guides' ? focus.guideId : null
    };
  }

  /** Opens the panel with a question ready to send. */
  ask(question = ''): void {
    if (question !== '') this.draft = question;
    if (page.route.id !== '/(app)/assistant') this.panel = true;
  }

  async send(text: string, photos: readonly EncodedPhoto[] = []): Promise<void> {
    const question = text.trim();
    if (question === '' || this.busy || !inTauri) return;
    this.exchanges.push({
      question,
      photos: photos.map((p) => p.url),
      parts: [],
      sources: [],
      finish: null,
      error: null
    });
    const exchange = this.exchanges.at(-1);
    if (!exchange) return;
    try {
      if (this.session === null) {
        const started = unwrap(await commands.agentStart());
        this.session = started.id;
        this.model = started.model;
      }
      const session = this.session;
      const channel = new Channel<AgentEvent>();
      channel.onmessage = (event) => {
        if (exchange.finish === null) this.apply(exchange, event);
      };
      const answer = unwrap(
        await commands.agentAsk(
          session,
          question,
          photos.map((p) => ({ media_type: p.mediaType, data: p.data })),
          this.place(),
          i18n.current,
          channel
        )
      );
      this.links = answer.links;
      exchange.finish = answer.finish;
    } catch (error) {
      const failure = asIpcError(error);
      if (failure.code === 'ai_cancelled') exchange.finish = 'stopped';
      else {
        exchange.error = failure;
        exchange.finish = 'complete';
      }
    }
    this.settle(exchange);
  }

  apply(exchange: Exchange, event: AgentEvent): void {
    switch (event.kind) {
      case 'text': {
        const last = exchange.parts.at(-1);
        if (last?.kind === 'text') last.text += event.text;
        else exchange.parts.push({ kind: 'text', text: event.text });
        break;
      }
      case 'tool': {
        const known = exchange.parts.find((p) => p.kind === 'tool' && p.id === event.id);
        if (known?.kind === 'tool') known.status = event.status;
        else {
          exchange.parts.push({
            kind: 'tool',
            id: event.id,
            name: event.name,
            status: event.status
          });
        }
        // The garage on screen has to show what was just added or changed.
        if (event.status === 'done' && ['add_car', 'update_car'].includes(event.name)) {
          void garage.load();
        }
        break;
      }
      case 'confirm':
        exchange.parts.push({
          kind: 'confirm',
          id: event.id,
          action: event.action,
          answer: 'open'
        });
        break;
      case 'source': {
        const { url, title } = event;
        if (!exchange.sources.some((s) => s.url === url)) exchange.sources.push({ url, title });
        break;
      }
      case 'open':
        void this.show(event.page, event.id ?? null, event.download);
        break;
    }
  }

  /** Nothing may keep spinning or waiting once the answer is over. */
  private settle(exchange: Exchange): void {
    for (const part of exchange.parts) {
      if (part.kind === 'tool' && part.status === 'running') part.status = 'failed';
      if (part.kind === 'confirm' && part.answer === 'open') part.answer = 'no';
    }
  }

  async reply(part: Extract<Part, { kind: 'confirm' }>, approved: boolean): Promise<void> {
    if (part.answer !== 'open' || this.session === null) return;
    part.answer = approved ? 'yes' : 'no';
    unwrap(await commands.agentReply(this.session, part.id, approved));
  }

  private async show(target: AgentPage, id: string | null, download: boolean): Promise<void> {
    // The conversation stays in view when the page behind it changes.
    if (target !== 'assistant') this.panel = true;
    switch (target) {
      case 'garage':
        return goto(resolve('/(app)/garage'));
      case 'start':
        return goto(resolve('/(app)/start'));
      case 'add_car':
        return goto(resolve('/(app)/garage/new'));
      case 'car':
        if (id) return goto(resolve('/(app)/garage/[id]', { id }));
        return;
      case 'prepare':
        if (id && !prepare.busy) prepare.forCar(id);
        return goto(resolve('/(app)/prepare'));
      case 'job':
        await goto(resolve('/(app)/prepare'));
        // Leaving a running download or write would hide it from the user.
        if (id && prepare.job?.id !== id && !prepare.busy) await prepare.resume(id);
        if (download && prepare.job?.id === id) void prepare.download();
        return;
      case 'guides':
        focus.wantedGuide = id;
        return goto(resolve('/(app)/guides'));
      case 'library':
        return goto(resolve('/(app)/library'));
      case 'drives':
        return goto(resolve('/(app)/drives'));
      case 'settings':
        return goto(resolve('/(app)/settings'));
      case 'assistant':
        return goto(resolve('/(app)/assistant'));
    }
  }

  async stop(): Promise<void> {
    if (this.session !== null) unwrap(await commands.agentCancel(this.session));
  }

  /** Forgets the conversation; the next question starts a new one. */
  async clear(): Promise<void> {
    const session = this.session;
    this.session = null;
    this.exchanges = [];
    this.links = [];
    this.model = null;
    if (session !== null && inTauri) unwrap(await commands.agentEnd(session));
  }
}

export const assistant = new Assistant();
