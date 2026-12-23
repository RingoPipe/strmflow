import React from 'react';
import { formatModalLoadError } from './lazyModalSlotHelpers';
import { ModalLoadErrorShell } from './ModalLoadErrorShell';
import type { ModalErrorBoundaryProps, ModalErrorBoundaryState } from './types';

export class LocalModalErrorBoundary extends React.Component<
  ModalErrorBoundaryProps,
  ModalErrorBoundaryState
> {
  constructor(props: ModalErrorBoundaryProps) {
    super(props);
    this.state = {
      hasError: false,
      errorMessage: '',
      prevOpen: props.open,
    };
  }

  static getDerivedStateFromError(error: unknown): Partial<ModalErrorBoundaryState> {
    return {
      hasError: true,
      errorMessage: formatModalLoadError(error),
    };
  }

  static getDerivedStateFromProps(
    props: ModalErrorBoundaryProps,
    state: ModalErrorBoundaryState
  ): Partial<ModalErrorBoundaryState> | null {
    if (props.open !== state.prevOpen) {
      if (props.open && state.hasError) {
        return {
          prevOpen: props.open,
          hasError: false,
          errorMessage: '',
        };
      }
      return { prevOpen: props.open };
    }
    return null;
  }

  componentDidCatch(error: unknown, info: React.ErrorInfo): void {
    console.error(`[StrmFlow LazyModalSlot:${this.props.label}]`, error, info.componentStack);
    this.props.onError();
  }

  handleRetry = () => {
    this.props.onRetry();
    this.setState({ hasError: false, errorMessage: '' });
  };

  render() {
    if (!this.state.hasError) {
      return this.props.children;
    }

    return (
      <ModalLoadErrorShell
        open={this.props.open}
        label={this.props.label}
        contextDescription={this.props.contextDescription}
        errorMessage={this.state.errorMessage}
        onClose={this.props.onClose}
        onRetry={this.handleRetry}
      />
    );
  }
}
