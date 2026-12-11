import { Channel } from '@tauri-apps/api/core';
import {
  commands,
  IpcError,
  unwrap,
  type AiUsage,
  type AnswerFinish,
  type AssistantSession
} from '#lib/ipc/index.ts';

export interface Turn {
  question: string;
  answer: string;
  /** Null while the answer is still streaming. */
  finish: AnswerFinish | null;
  error: IpcError | null;
  usage: AiUsage | null;
}

function asIpcError(error: unknown): IpcError {
  return error instanceof IpcError ? error : new IpcError({ code: 'unknown', params: {} });
}

/** One conversation: the assistant on a recipe, or an error explanation. */
export class Chat {
  session = $state<AssistantSession | null>(null);
  turns = $state<Turn[]>([]);
  starting = $state(false);
  error = $state<IpcError | null>(null);

  constructor(private readonly open: () => Promise<AssistantSession>) {}

  get asking(): boolean {
    return this.turns.some((t) => t.finish === null && t.error === null);
  }

  /** Builds the context; nothing is sent to the API yet. */
  async start(): Promise<void> {
    this.starting = true;
    this.error = null;
    try {
      this.session = await this.open();
    } catch (error) {
      this.error = asIpcError(error);
    } finally {
      this.starting = false;
    }
  }

  async ask(question: string): Promise<void> {
    const session = this.session;
    const text = question.trim();
    if (!session || text === '' || this.asking) return;
    this.turns.push({ question: text, answer: '', finish: null, error: null, usage: null });
    const turn = this.turns[this.turns.length - 1];
    if (!turn) return;
    const channel = new Channel<string>();
    channel.onmessage = (piece) => {
      turn.answer += piece;
    };
    try {
      const answer = unwrap(await commands.assistantAsk(session.id, text, channel));
      turn.answer = answer.text;
      turn.finish = answer.finish;
      turn.usage = answer.usage;
    } catch (error) {
      turn.error = asIpcError(error);
    }
  }

  async cancel(): Promise<void> {
    if (this.session) await commands.assistantCancel(this.session.id);
  }

  async end(): Promise<void> {
    const session = this.session;
    this.session = null;
    this.turns = [];
    if (session) await commands.assistantEnd(session.id);
  }
}
