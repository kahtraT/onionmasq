package org.torproject.artitoyvpn.utils;

import androidx.test.espresso.NoMatchingViewException;
import androidx.test.espresso.ViewAssertion;
import androidx.test.espresso.ViewInteraction;
import junit.framework.AssertionFailedError;

    public class CustomInteractions {
        public static ViewInteraction tryResolve(ViewInteraction viewInteraction, int maxTries) {
            return tryResolve(viewInteraction, null, maxTries);
        }

        public static ViewInteraction tryResolve(ViewInteraction viewInteraction, ViewAssertion assertion) {
            return tryResolve(viewInteraction, assertion, 10);
        }

        public static ViewInteraction tryResolve(ViewInteraction viewInteraction, ViewAssertion assertion, int maxTries) {
            for (int i = 0; i < maxTries; i++) {
                try {
                    if (assertion != null) {
                        viewInteraction.check(assertion);
                    }
                    return viewInteraction;
                } catch (Throwable exception) {
                    if (exception instanceof AssertionFailedError || exception instanceof NoMatchingViewException) {
                        System.out.println("NoMatchingViewException attempt: " + i);
                        exception.printStackTrace();
                        if (i == maxTries - 1) {
                            throw new RuntimeException(exception);
                        }
                        try {
                            Thread.sleep(1000);
                        } catch (InterruptedException e) {
                            e.printStackTrace();
                        }
                    } else {
                        throw new RuntimeException(exception);
                    }
                }
            }

            throw new AssertionError("failed to resolve viewInteraction");
        }

}
