// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';

import { expectAccessibleInBothThemes } from '../test/themes';
import { Alert } from './Alert';
import { Badge, type Tone } from './Badge';
import { Button } from './Button';
import { Card } from './Card';
import { CardBody } from './CardBody';
import { CardFooter } from './CardFooter';
import { CardHeader } from './CardHeader';
import { Chip } from './Chip';

const TONES: Tone[] = ['info', 'success', 'attention', 'identity', 'error'];

describe('Card', () => {
  it('renders a header with title, subtitle and actions, a body and a footer', () => {
    render(
      <Card>
        <CardHeader title="Receiver" subtitle="Airspy Mini" actions={<Button>Edit</Button>} />
        <CardBody>Body</CardBody>
        <CardFooter>
          <Button variant="primary">Save</Button>
        </CardFooter>
      </Card>,
    );
    expect(screen.getByRole('heading', { level: 2, name: 'Receiver' })).toHaveClass('card-title');
    expect(screen.getByText('Airspy Mini')).toHaveClass('card-subtitle');
    expect(screen.getByRole('button', { name: 'Edit' }).parentElement).toHaveClass('card-actions');
    expect(screen.getByText('Body')).toHaveClass('card-body');
    expect(screen.getByRole('button', { name: 'Save' }).parentElement).toHaveClass('card-footer');
  });

  it('follows the heading level of the page outline and can be flat', () => {
    const { container } = render(
      <Card flat>
        <CardHeader title="Nested" level={3} />
      </Card>,
    );
    expect(screen.getByRole('heading', { level: 3, name: 'Nested' })).toBeInTheDocument();
    expect(container.firstElementChild).toHaveClass('card', 'card-flat');
  });

  it('has no accessibility violations in both themes', async () => {
    await expectAccessibleInBothThemes(
      <Card>
        <CardHeader title="Receiver" subtitle="Airspy Mini" actions={<Button>Edit</Button>} />
        <CardBody>Body</CardBody>
        <CardFooter>
          <Button variant="primary">Save</Button>
        </CardFooter>
      </Card>,
    );
  });
});

describe('Badge', () => {
  it.each(TONES)('renders the %s tone', (tone) => {
    render(<Badge tone={tone}>State</Badge>);
    expect(screen.getByText('State')).toHaveClass('badge', tone);
  });

  it('is neutral by default and the dot can be removed', () => {
    render(
      <>
        <Badge>Neutral</Badge>
        <Badge dot={false}>Plain</Badge>
      </>,
    );
    expect(screen.getByText('Neutral')).toHaveClass('badge');
    expect(screen.getByText('Plain')).toHaveClass('no-dot');
  });

  it('has no accessibility violations in both themes', async () => {
    await expectAccessibleInBothThemes(
      <>
        {TONES.map((tone) => (
          <Badge key={tone} tone={tone}>
            {tone}
          </Badge>
        ))}
      </>,
    );
  });
});

describe('Chip', () => {
  it.each(TONES)('renders the %s tone', (tone) => {
    render(<Chip tone={tone}>Tag</Chip>);
    expect(screen.getByText('Tag')).toHaveClass('chip', tone);
  });

  it('has no remove button unless asked', () => {
    render(<Chip>Tag</Chip>);
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('removes with the keyboard through a named button', async () => {
    const onRemove = vi.fn();
    const user = userEvent.setup();
    render(<Chip remove={{ label: 'Remove Tag', onRemove }}>Tag</Chip>);
    await user.tab();
    expect(screen.getByRole('button', { name: 'Remove Tag' })).toHaveFocus();
    await user.keyboard('{Enter}');
    expect(onRemove).toHaveBeenCalledTimes(1);
  });

  it('has no accessibility violations in both themes', async () => {
    await expectAccessibleInBothThemes(
      <>
        {TONES.map((tone) => (
          <Chip key={tone} tone={tone} remove={{ label: `Remove ${tone}`, onRemove: () => undefined }}>
            {tone}
          </Chip>
        ))}
      </>,
    );
  });
});

describe('Alert', () => {
  it.each(['info', 'success', 'attention', 'error'] as const)('renders the %s tone with an icon', (tone) => {
    const { container } = render(<Alert tone={tone}>Message</Alert>);
    expect(container.firstElementChild).toHaveClass('alert', tone);
    expect(container.querySelector('svg.icon')).not.toBeNull();
  });

  it('announces an error assertively and the other roles politely', () => {
    render(
      <>
        <Alert tone="error">Failed</Alert>
        <Alert tone="info">Note</Alert>
      </>,
    );
    expect(screen.getByRole('alert')).toHaveTextContent('Failed');
    expect(screen.getByRole('status')).toHaveTextContent('Note');
  });

  it('shows an optional title', () => {
    render(
      <Alert tone="attention" title="Attention">
        Message
      </Alert>,
    );
    expect(screen.getByText('Attention')).toHaveClass('alert-title');
  });

  it('has no accessibility violations in both themes', async () => {
    await expectAccessibleInBothThemes(
      <>
        <Alert tone="info" title="Info">
          Message
        </Alert>
        <Alert tone="success">Message</Alert>
        <Alert tone="attention">Message</Alert>
        <Alert tone="error">Message</Alert>
      </>,
    );
  });
});
