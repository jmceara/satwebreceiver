// SPDX-License-Identifier: GPL-3.0-or-later

/** Reads a file the operator chose, in the browser: nothing leaves the page until the form is sent. */
function read<T>(start: (reader: FileReader) => void, done: (reader: FileReader) => T): Promise<T> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      resolve(done(reader));
    };
    reader.onerror = () => {
      reject(new Error('The file could not be read.'));
    };
    start(reader);
  });
}

/** The text of a file, read as UTF-8. */
export function readAsText(file: Blob): Promise<string> {
  return read(
    (reader) => {
      reader.readAsText(file);
    },
    (reader) => (typeof reader.result === 'string' ? reader.result : ''),
  );
}

/** The bytes of a file in standard base64. */
export function readAsBase64(file: Blob): Promise<string> {
  return read(
    (reader) => {
      reader.readAsDataURL(file);
    },
    (reader) => {
      const url = typeof reader.result === 'string' ? reader.result : '';
      return url.slice(url.indexOf(',') + 1);
    },
  );
}
