import type { TelegramVariableSpec } from './templateEngine';

export function createVariableSpec(
  label: string,
  token: string,
  desc: string,
  sample: string,
  group: string,
  rawHtml?: boolean
): TelegramVariableSpec {
  return rawHtml
    ? { label, token, desc, sample, group, rawHtml }
    : { label, token, desc, sample, group };
}
