// SPDX-License-Identifier: GPL-3.0-or-later

import type { ApiClientError } from '../../api/errors';
import { isApiClientError } from '../../api/errors';
import type { TranslationKey } from '../../i18n/catalog';
import {
  PASSWORD_MAX,
  PASSWORD_MIN_LENGTH,
  validateNewPassword,
  type PasswordProblems,
} from '../../app/ChangePasswordForm';

/** The form of a user name (`docs/security/authentication.md#implementation-state`): 3 to 32 characters. */
const USER_NAME_FORM = /^[A-Za-z0-9][A-Za-z0-9._-]{2,31}$/u;

/** The problem of a user name the server would refuse, as a catalog key; `undefined` when it is fine. */
export function userNameProblem(name: string): TranslationKey | undefined {
  if (name === '') return 'administration.userName.required';
  return USER_NAME_FORM.test(name) ? undefined : 'administration.userName.invalid';
}

export type NewPasswordFieldProblems = Partial<Record<'password' | 'confirm', TranslationKey>>;

/**
 * The checks of a password an administrator sets for another user: the rules of a password (12 to
 * 128 characters, not the user name) and that both entries agree.
 */
export function setPasswordProblems(userName: string, password: string, confirmation: string): NewPasswordFieldProblems {
  const found: PasswordProblems = validateNewPassword(userName, password, confirmation);
  const problems: NewPasswordFieldProblems = {};
  if (found.next !== undefined) problems.password = found.next;
  if (found.confirm !== undefined) problems.confirm = found.confirm;
  return problems;
}

export { PASSWORD_MAX, PASSWORD_MIN_LENGTH };

/**
 * The field problems the server reports for the user creation, reset and first-access requests:
 * the user name, the password and the setup code.
 */
export function serverFieldProblems(error: unknown): Partial<Record<'userName' | 'password' | 'code', TranslationKey>> {
  if (!isApiClientError(error)) return {};
  return fieldsOf(error);
}

function fieldsOf(error: ApiClientError): Partial<Record<'userName' | 'password' | 'code', TranslationKey>> {
  const problems: Partial<Record<'userName' | 'password' | 'code', TranslationKey>> = {};
  if (error.code === 'auth.invalid_user_name') problems.userName = 'administration.userName.invalid';
  if (error.code === 'auth.user_exists') problems.userName = 'administration.userName.exists';
  if (error.code === 'auth.setup_code_invalid') problems.code = 'administration.firstAccess.codeInvalid';
  for (const problem of error.fields) {
    if (problem.field === 'password') {
      problems.password ??=
        problem.code === 'auth.password_too_short'
          ? 'password.tooShort'
          : problem.code === 'auth.password_too_long'
            ? 'password.tooLong'
            : problem.code === 'auth.password_same_as_user_name'
              ? 'password.sameAsUserName'
              : 'password.required';
    }
  }
  return problems;
}
