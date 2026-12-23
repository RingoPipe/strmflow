import { useState } from 'react';
import type { GoogleAccount } from '../../../types/accounts';
import type { DriveRecord } from '../../../types/drives';
import {
  createDefaultImportForm,
  createDefaultNewDrive,
  createEditDriveState,
  type EditDriveState,
} from './driveTreeForms';

export function useDriveModalState({ accounts }: { accounts: GoogleAccount[] }) {
  const [showAddModal, setShowAddModal] = useState(false);
  const [showImportModal, setShowImportModal] = useState(false);
  const [editDrive, setEditDrive] = useState<EditDriveState | null>(null);
  const [savingEdit, setSavingEdit] = useState(false);

  const defaultAccountId = accounts[0]?.id || '';
  const [newDrive, setNewDrive] = useState(() => createDefaultNewDrive(defaultAccountId));
  const [importForm, setImportForm] = useState(() => createDefaultImportForm(defaultAccountId));

  const resetNewDrive = () => {
    setNewDrive(createDefaultNewDrive(accounts[0]?.id || ''));
  };

  const resetImportForm = () => {
    setImportForm(createDefaultImportForm(accounts[0]?.id || ''));
  };

  const openAddDriveModal = () => {
    resetNewDrive();
    setShowAddModal(true);
  };

  const closeAddDriveModal = () => {
    setShowAddModal(false);
    resetNewDrive();
  };

  const openImportBenchDbModal = () => {
    resetImportForm();
    setShowImportModal(true);
  };

  const closeImportBenchDbModal = () => {
    setShowImportModal(false);
    resetImportForm();
  };

  const openEditDriveModal = (d: DriveRecord) => {
    setEditDrive(createEditDriveState(d));
  };

  return {
    showAddModal,
    setShowAddModal,
    showImportModal,
    setShowImportModal,
    editDrive,
    setEditDrive,
    savingEdit,
    setSavingEdit,
    newDrive,
    setNewDrive,
    resetNewDrive,
    openAddDriveModal,
    closeAddDriveModal,
    importForm,
    setImportForm,
    resetImportForm,
    openImportBenchDbModal,
    closeImportBenchDbModal,
    openEditDriveModal,
  };
}
