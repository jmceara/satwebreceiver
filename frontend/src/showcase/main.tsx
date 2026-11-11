// SPDX-License-Identifier: GPL-3.0-or-later

// Development-only page: lists every design-system component and variant. Its texts are
// demonstration content and are not part of the product.

import { Pencil, Trash2 } from 'lucide-react';
import { StrictMode, useState } from 'react';
import { createRoot } from 'react-dom/client';

import { currentTheme, setTheme } from '../app/theme';
import { Alert } from '../components/Alert';
import { Badge } from '../components/Badge';
import { Button, type ButtonVariant } from '../components/Button';
import { Card } from '../components/Card';
import { CardBody } from '../components/CardBody';
import { CardFooter } from '../components/CardFooter';
import { CardHeader } from '../components/CardHeader';
import { Chip } from '../components/Chip';
import { ConfirmDialog } from '../components/ConfirmDialog';
import { Field } from '../components/Field';
import { FormGrid } from '../components/FormGrid';
import { Icon } from '../components/Icon';
import { IconButton } from '../components/IconButton';
import { Input } from '../components/Input';
import { Modal } from '../components/Modal';
import { SectionNav } from '../components/SectionNav';
import { Select } from '../components/Select';
import { Switch } from '../components/Switch';
import { TabPanel } from '../components/TabPanel';
import { Tabs } from '../components/Tabs';
import { Textarea } from '../components/Textarea';
import '../styles/index.css';

const VARIANTS: ButtonVariant[] = ['primary', 'secondary', 'ghost', 'success', 'danger', 'danger-solid', 'outline'];
const TONES = ['info', 'success', 'attention', 'identity', 'error'] as const;
const TABS = [
  { id: 'a', label: 'General' },
  { id: 'b', label: 'Network' },
  { id: 'c', label: 'Receivers' },
];

function Showcase() {
  const [theme, setThemeState] = useState(currentTheme());
  const [tab, setTab] = useState('a');
  const [section, setSection] = useState('a');
  const [modal, setModal] = useState(false);
  const [confirm, setConfirm] = useState(false);
  return (
    <main style={{ maxWidth: 960, margin: '0 auto', padding: 16, display: 'grid', gap: 16 }}>
      <Card>
        <CardHeader
          title="Design system"
          subtitle="Development page"
          actions={
            <Button
              onClick={() => {
                const next = theme === 'dark' ? 'light' : 'dark';
                setTheme(next);
                setThemeState(next);
              }}
            >
              Theme: {theme}
            </Button>
          }
        />
        <CardBody>
          <p>Body text 15 px. Operational value: <span className="mono">137.100 MHz</span></p>
        </CardBody>
        <CardFooter>
          <Button variant="primary">Save</Button>
        </CardFooter>
      </Card>

      <Card>
        <CardHeader title="Buttons" level={2} />
        <CardBody>
          <div className="button-group">
            {VARIANTS.map((variant) => (
              <Button key={variant} variant={variant}>{variant}</Button>
            ))}
            <Button size="small">small</Button>
            <Button size="large" variant="primary">large</Button>
            <Button disabled>disabled</Button>
            <IconButton label="Edit" tone="edit"><Icon icon={Pencil} /></IconButton>
            <IconButton label="Delete" tone="danger"><Icon icon={Trash2} /></IconButton>
          </div>
        </CardBody>
      </Card>

      <Card>
        <CardHeader title="Fields" />
        <CardBody>
          <FormGrid>
            <Field label="Frequency (MHz)" help="Center frequency" required flag={{ kind: 'reception', text: 'Affects reception' }}>
              {(control) => <Input {...control} defaultValue="1694.1" />}
            </Field>
            <Field label="Port" flag={{ kind: 'restart', text: 'Restart required' }} error="Must be 1024-65535">
              {(control) => <Input {...control} defaultValue="80" />}
            </Field>
            <Field label="Mode">
              {(control) => (
                <Select {...control}>
                  <option>HRIT</option>
                  <option>LRIT</option>
                </Select>
              )}
            </Field>
            <Field label="Read-only">{(control) => <Input {...control} readOnly defaultValue="fixed" />}</Field>
            <Field label="Notes" wide>{(control) => <Textarea {...control} />}</Field>
            <Switch label="Bias-T" help="Powers the antenna amplifier" />
            <Switch label="AGC" defaultChecked />
          </FormGrid>
        </CardBody>
      </Card>

      <Card>
        <CardHeader title="Badges, chips and alerts" />
        <CardBody>
          <div className="stack" style={{ display: 'grid', gap: 12 }}>
            <div className="button-group">
              <Badge>neutral</Badge>
              {TONES.map((tone) => <Badge key={tone} tone={tone}>{tone}</Badge>)}
            </div>
            <div className="button-group">
              <Chip>neutral</Chip>
              {TONES.map((tone) => (
                <Chip key={tone} tone={tone} remove={{ label: `Remove ${tone}`, onRemove: () => undefined }}>{tone}</Chip>
              ))}
            </div>
            <Alert tone="info" title="Information">Persistent notice.</Alert>
            <Alert tone="success">Saved.</Alert>
            <Alert tone="attention" title="Attention">Check the antenna.</Alert>
            <Alert tone="error" title="Error">Device not found.</Alert>
          </div>
        </CardBody>
      </Card>

      <Card>
        <CardHeader title="Tabs, section menu and dialogs" />
        <CardBody>
          <Tabs label="Sections" idPrefix="show" items={TABS} selected={tab} onSelect={setTab} />
          {TABS.map((item) => (
            <TabPanel key={item.id} idPrefix="show" id={item.id} selected={item.id === tab}>Panel {item.label}</TabPanel>
          ))}
          <div style={{ marginTop: 16 }}>
            <SectionNav label="Section menu" items={TABS} current={section} onSelect={setSection} />
          </div>
        </CardBody>
        <CardFooter>
          <Button onClick={() => { setModal(true); }}>Open modal</Button>
          <Button variant="danger" onClick={() => { setConfirm(true); }}>Delete</Button>
        </CardFooter>
      </Card>

      <Modal
        open={modal}
        title="Edit receiver"
        closeLabel="Close"
        onClose={() => { setModal(false); }}
        footer={
          <>
            <Button onClick={() => { setModal(false); }}>Cancel</Button>
            <Button variant="primary" onClick={() => { setModal(false); }}>Save</Button>
          </>
        }
      >
        <Field label="Name">{(control) => <Input {...control} />}</Field>
        <Alert tone="info">Esc and outside clicks do not close this dialog.</Alert>
        {Array.from({ length: 12 }, (_, i) => <p key={i}>Scrolling body line {i + 1}</p>)}
      </Modal>
      <ConfirmDialog
        open={confirm}
        title="Delete profile"
        message="This cannot be undone."
        confirmLabel="Delete"
        cancelLabel="Keep"
        closeLabel="Close"
        onCancel={() => { setConfirm(false); }}
        onConfirm={() => { setConfirm(false); }}
      />
    </main>
  );
}

const container = document.getElementById('root');
if (container !== null) {
  createRoot(container).render(
    <StrictMode>
      <Showcase />
    </StrictMode>,
  );
}
