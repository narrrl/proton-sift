// JNI contract of rustls-platform-verifier 0.6.2. See NOTICE.md.
package org.rustls.platformverifier

import android.content.Context
import android.net.http.X509TrustManagerExtensions
import android.os.Build
import androidx.annotation.Keep
import java.security.KeyStore
import java.security.cert.*
import java.util.Date
import javax.net.ssl.TrustManagerFactory
import javax.net.ssl.X509TrustManager

// rustls reads these two fields directly by name, including on failure.
@Keep
internal class VerificationResult(val code: Int, val message: String)

@Keep
internal object CertificateVerifier {
    private val trust by lazy {
        val factory = TrustManagerFactory.getInstance(TrustManagerFactory.getDefaultAlgorithm())
        factory.init(null as KeyStore?)
        X509TrustManagerExtensions(factory.trustManagers.filterIsInstance<X509TrustManager>().first())
    }

    // Android checks the trust chain and network security policy. Rustls checks
    // the hostname after this returns success. Never retry a rejected chain.
    @JvmStatic
    @Synchronized
    @Suppress("UNUSED_PARAMETER", "unused")
    private fun verifyCertificateChain(
        context: Context, serverName: String, authMethod: String, allowedEkus: Array<String>,
        ocspResponse: ByteArray?, time: Long, certChain: Array<ByteArray>
    ): VerificationResult {
        if (certChain.isEmpty()) return VerificationResult(5, "Empty chain")
        return try {
            val factory = CertificateFactory.getInstance("X.509")
            val chain = certChain.map {
                factory.generateCertificate(it.inputStream()) as X509Certificate
            }.toTypedArray()
            val leaf = chain.first()
            leaf.checkValidity(Date(time))
            if (leaf.extendedKeyUsage?.none { it in allowedEkus } == true)
                return VerificationResult(6, "Invalid server key usage")

            if (Build.VERSION.SDK_INT >= 36) {
                trust.checkServerTrusted(chain, ocspResponse, null, authMethod, serverName)
            } else {
                val verified = trust.checkServerTrusted(chain, authMethod, serverName)
                // Older Android cannot pass stapled status to the trust manager.
                // Validate it when provided. An absent staple does not warrant a
                // second PKIX pass that requires a network OCSP responder.
                if (ocspResponse != null) {
                    val validator = CertPathValidator.getInstance("PKIX")
                    val checker = validator.revocationChecker as PKIXRevocationChecker
                    checker.options = setOf(PKIXRevocationChecker.Option.ONLY_END_ENTITY,
                        PKIXRevocationChecker.Option.NO_FALLBACK)
                    checker.ocspResponses = mapOf(leaf to ocspResponse)
                    val params = PKIXParameters(setOf(TrustAnchor(verified.last(), null)))
                    params.isRevocationEnabled = false // Use the explicit checker exactly once.
                    params.addCertPathChecker(checker)
                    validator.validate(factory.generateCertPath(verified.dropLast(1)), params)
                }
            }
            VerificationResult(0, "OK")
        } catch (_: CertificateExpiredException) {
            VerificationResult(2, "Expired")
        } catch (_: CertificateNotYetValidException) {
            VerificationResult(2, "Not yet valid")
        } catch (e: CertPathValidatorException) {
            if (e.reason == CertPathValidatorException.BasicReason.REVOKED)
                VerificationResult(4, "Revoked")
            else VerificationResult(3, "Certificate status check failed")
        } catch (_: CertificateException) {
            VerificationResult(3, "Android rejected the certificate")
        } catch (_: Exception) {
            VerificationResult(1, "Platform verifier unavailable")
        }
    }
}
