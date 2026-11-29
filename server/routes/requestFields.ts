import { HttpError } from '../services/httpError.js';

/**
 * Reads an optional string body field. `undefined` and `null` mean "not provided";
 * any other non-string value is rejected with 400.
 */
export function optionalString(value: unknown, errorMessage: string): string | undefined {
  if (value === undefined || value === null) {
    return undefined;
  }
  if (typeof value !== 'string') {
    throw new HttpError(400, errorMessage);
  }
  return value;
}

/** Same contract as `optionalString`, for a list of commit message templates. */
export function optionalTemplates(value: unknown): string[] | undefined {
  if (value === undefined || value === null) {
    return undefined;
  }
  if (!Array.isArray(value) || !value.every((item) => typeof item === 'string')) {
    throw new HttpError(400, 'Giá trị messageTemplates phải là danh sách chuỗi.');
  }
  return value;
}

/** Returns the trimmed repository path, or an empty string when the configured one applies. */
export function optionalRepoPath(value: unknown): string {
  return optionalString(value, 'Đường dẫn repository không hợp lệ.')?.trim() ?? '';
}
