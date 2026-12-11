import { m } from '#lib/paraglide/messages.js';

export function modelLabel(model: string): string {
  switch (model) {
    case 'claude-haiku-5-5':
      return m['ai.model_haiku']();
    case 'claude-sonnet-5-5':
      return m['ai.model_sonnet']();
    case 'claude-opus-5-5':
      return m['ai.model_opus']();
    default:
      return model;
  }
}
