import { useCallback, useRef, useState } from 'react';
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
  const defaultAccountIdRef = useRef(defaultAccountId);
  defaultAccountIdRef.current = defaultAccountId;

  const [newDrive, setNewDrive] = useState(() => createDefaultNewDrive(defaultAccountId));
  const [importForm, setImportForm] = useState(() => createDefaultImportForm(defaultAccountId));

  const resetNewDrive = useCallback(() => {
    setNewDrive(createDefaultNewDrive(defaultAccountIdRef.current));
  }, []);

  const resetImportForm = useCallback(() => {
    setImportForm(createDefaultImportForm(defaultAccountIdRef.current));
  }, []);

  const openAddDriveModal = useCallback(() => {
    resetNewDrive();
    setShowAddModal(true);
  }, [resetNewDrive]);

  const closeAddDriveModal = useCallback(() => {
    setShowAddModal(false);
    resetNewDrive();
  }, [resetNewDrive]);

  const openImportBenchDbModal = useCallback(() => {
    resetImportForm();
    setShowImportModal(true);
  }, [resetImportForm]);

  const closeImportBenchDbModal = useCallback(() => {
    setShowImportModal(false);
    resetImportForm();
  }, [resetImportForm]);

  const openEditDriveModal = useCallback((d: DriveRecord) => {
    setEditDrive(createEditDriveState(d));
  }, []);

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
