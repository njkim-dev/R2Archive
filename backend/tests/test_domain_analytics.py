import os
import unittest
from unittest.mock import patch
os.environ.setdefault('SESSION_SECRET','synthetic-regression-test-secret-0001')
from fastapi import HTTPException, Response
from routers import analytics


class DomainAnalyticsTests(unittest.TestCase):
    def test_summary_retains_admin_gate_and_never_exposes_visitors(self):
        with patch.object(analytics,'require_admin',side_effect=HTTPException(403)):
            with self.assertRaises(HTTPException):
                analytics.analytics_summary(None, Response())
        with patch.object(analytics,'require_admin',return_value={'id':1}):
            response=Response()
            result=analytics.analytics_summary(None, response)
            self.assertTrue(result['disabled'])
            for key in ('totals','pages','series','domains','referrers','recent','main_to_music'):
                self.assertFalse(result[key])
            self.assertEqual(response.headers['cache-control'],'private, no-store')
