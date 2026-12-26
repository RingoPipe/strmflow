import type { PathRule, RegexMappingRule } from '../../../types/common';

export interface PathRuleValidation {
  fromError?: string;
  toError?: string;
}

export interface RegexRuleValidation {
  regexError?: string;
}

export interface HeaderEntryValidation {
  keyError?: string;
  valueError?: string;
}

const RUST_INLINE_FLAGS_RE = /^(?:\(\?[imsuxU-]+\))+/;
const HTTP_HEADER_TOKEN_RE = /^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/;
const HEADER_CRLF_RE = /[\r\n]/;

export function validatePathRules(rules: PathRule[]): PathRuleValidation[] {
  const safeRules = Array.isArray(rules) ? rules : [];
  const seenFrom = new Set<string>();

  return safeRules.map((rule) => {
    const fromRaw = typeof rule?.from_prefix === 'string' ? rule.from_prefix : '';
    const toRaw = typeof rule?.to_prefix === 'string' ? rule.to_prefix : '';
    const fromTrimmed = fromRaw.trim();
    const toTrimmed = toRaw.trim();
    const result: PathRuleValidation = {};

    if ((fromRaw.length > 0 && !fromTrimmed) || (!fromTrimmed && toTrimmed.length > 0)) {
      result.fromError = '源路径前缀不能为空';
    } else if (fromTrimmed) {
      if (seenFrom.has(fromTrimmed)) {
        result.fromError = '存在重复的源路径前缀';
      } else {
        seenFrom.add(fromTrimmed);
      }
    }

    if (toRaw.length > 0 && !toTrimmed) {
      result.toError = '目标路径前缀不能为空白字符';
    }

    return result;
  });
}

export function validateRegexPattern(pattern: string): string | null {
  const normalized = pattern.replace(RUST_INLINE_FLAGS_RE, '');
  try {
    new RegExp(normalized);
    return null;
  } catch {
    return '正则表达式语法无效';
  }
}

export function validateRegexRules(rules: RegexMappingRule[]): RegexRuleValidation[] {
  const safeRules = Array.isArray(rules) ? rules : [];
  const seenRegex = new Set<string>();

  return safeRules.map((rule) => {
    const regexRaw = typeof rule?.regex === 'string' ? rule.regex : '';
    const replacementRaw = typeof rule?.replacement === 'string' ? rule.replacement : '';
    const regexTrimmed = regexRaw.trim();
    const result: RegexRuleValidation = {};

    if (
      (regexRaw.length > 0 && !regexTrimmed) ||
      (!regexTrimmed && replacementRaw.trim().length > 0)
    ) {
      result.regexError = '正则表达式不能为空';
    } else if (regexTrimmed) {
      const syntaxError = validateRegexPattern(regexRaw);
      if (syntaxError) {
        result.regexError = syntaxError;
      } else if (seenRegex.has(regexTrimmed)) {
        result.regexError = '存在重复的正则表达式';
      } else {
        seenRegex.add(regexTrimmed);
      }
    }

    return result;
  });
}

export function validateHeaderEntries(entries: Array<[string, string]>): HeaderEntryValidation[] {
  const safeEntries = Array.isArray(entries) ? entries : [];
  const seenLower = new Set<string>();

  return safeEntries.map(([rawKey, rawVal]) => {
    const key = typeof rawKey === 'string' ? rawKey : '';
    const val = typeof rawVal === 'string' ? rawVal : '';
    const trimmedKey = key.trim();
    const result: HeaderEntryValidation = {};

    if (!trimmedKey) {
      result.keyError = '请求头名称不能为空';
    } else if (!HTTP_HEADER_TOKEN_RE.test(key)) {
      result.keyError = '请求头名称包含非法字符';
    } else {
      const lower = trimmedKey.toLowerCase();
      if (seenLower.has(lower)) {
        result.keyError = '存在重复的请求头名称';
      } else {
        seenLower.add(lower);
      }
    }

    if (HEADER_CRLF_RE.test(val)) {
      result.valueError = '请求头值不能包含换行符';
    }

    return result;
  });
}
